use crate::encoding::Encoding;
use crate::error::MarcError;
use crate::format::engine::{load_config, CompiledConfig};
use crate::raw::{OwnedRawRecord, RawRecord};
use crate::record::Record;

use lazy_static::lazy_static;

const UNIMARC_JSON: &str = include_str!("../../resources/unimarc.json");

lazy_static! {
    static ref COMPILED: CompiledConfig = {
        let (_, compiled) = load_config(UNIMARC_JSON).expect("invalid unimarc.json config");
        compiled
    };
}

/// Encoding declared in 100$a/26-29 (character sets G0 + G1), checked against the bytes.
///
/// Codes (UNIMARC manual, field 100): `01` ISO 646, `02` GOST 13052-67 (basic Cyrillic),
/// `03` ISO 5426 (extended Latin), `04` ISO 5427 (extended Cyrillic), `05` ISO 5428 (Greek),
/// `50` ISO 10646 / Unicode (UTF-8). French catalogues use `0103`.
/// Cyrillic and Greek sets are not supported: such records fall back to the byte check.
pub fn detect_encoding(record: &RawRecord<'_>) -> Result<Encoding, MarcError> {
    let declared = declared_character_sets(record).and_then(|(g0, g1)| {
        if g0 == *b"50" || g1 == *b"50" {
            Some(Encoding::Utf8)
        } else if g0 == *b"03" || g1 == *b"03" || g0 == *b"01" {
            Some(Encoding::Iso5426)
        } else {
            None
        }
    });
    Ok(super::check_declared_encoding(record, declared.unwrap_or(Encoding::Utf8), Encoding::Iso5426))
}

/// 100$a/26-27 (G0) and /28-29 (G1, blanks when absent).
fn declared_character_sets(record: &RawRecord<'_>) -> Option<([u8; 2], [u8; 2])> {
    let fields = record.fields().ok()?;
    for f in fields {
        let crate::raw::RawField::Data { tag, body, .. } = f else { continue };
        if &tag != b"100" {
            continue;
        }
        let mut pos = 0;
        while pos < body.len() {
            if body[pos] == 0x1E {
                break;
            }
            if body[pos] != 0x1F || pos + 1 >= body.len() {
                pos += 1;
                continue;
            }
            let code = body[pos + 1];
            let start = pos + 2;
            let mut end = start;
            while end < body.len() && body[end] != 0x1F && body[end] != 0x1E {
                end += 1;
            }
            if code == b'a' {
                let value = &body[start..end];
                if value.len() < 28 {
                    return None;
                }
                let g0 = [value[26], value[27]];
                let g1 = if value.len() >= 30 { [value[28], value[29]] } else { *b"  " };
                return Some((g0, g1));
            }
            pos = end;
        }
    }
    None
}

pub fn to_record(encoding: &Encoding, record: &RawRecord<'_>) -> Result<Record, MarcError> {
    COMPILED.to_record(encoding, record)
}

pub fn to_raw(encoding: &Encoding, record: &Record) -> Result<OwnedRawRecord, MarcError> {
    COMPILED.to_raw(encoding, record)
}
