use marc_rs::{BinaryReader, Encoding, MarcFormat, Record};

/// Minimal ISO 2709 record: leader + directory + data fields (tag, body without indicators).
fn iso2709(leader9: u8, fields: &[(&[u8; 3], &[u8])]) -> Vec<u8> {
    let mut directory = Vec::new();
    let mut data = Vec::new();
    for (tag, body) in fields {
        let mut field = b"  ".to_vec();
        field.extend_from_slice(body);
        field.push(0x1E);
        directory.extend_from_slice(*tag);
        directory.extend_from_slice(format!("{:04}{:05}", field.len(), data.len()).as_bytes());
        data.extend_from_slice(&field);
    }
    directory.push(0x1E);
    let base = 24 + directory.len();
    let total = base + data.len() + 1;
    let mut leader = format!("{:05}nam {}22{:05}   4500", total, leader9 as char, base).into_bytes();
    assert_eq!(leader.len(), 24);
    leader.extend_from_slice(&directory);
    leader.extend_from_slice(&data);
    leader.push(0x1D);
    leader
}

fn unimarc(charsets: &str, title: &[u8]) -> Vec<u8> {
    // 100$a: 26 positions of processing data, then G0/G1 and additional sets.
    let mut f100 = b"\x1Fa20260101d2026    m  y0frey".to_vec();
    assert_eq!(f100.len() - 2, 26);
    f100.extend_from_slice(charsets.as_bytes());
    f100.extend_from_slice(b"ba");
    let mut f200 = b"\x1Fa".to_vec();
    f200.extend_from_slice(title);
    iso2709(b' ', &[(b"100", &f100), (b"200", &f200)])
}

fn detect_with(bytes: &[u8], encoding_override: Option<Encoding>) -> (MarcFormat, Record) {
    let view = BinaryReader::new(bytes).next().expect("one record").expect("valid record");
    let format = MarcFormat::detect(view.as_raw(), encoding_override).unwrap();
    let record = format.to_record(view.as_raw()).unwrap();
    (format, record)
}

fn detected(bytes: &[u8]) -> (MarcFormat, String) {
    let (format, record) = detect_with(bytes, None);
    (format, record.title_main().unwrap_or_default().to_string())
}

#[test]
fn unimarc_0103_is_iso5426() {
    let (format, title) = detected(&unimarc("0103    ", b"Le gar\xD0con fran\xD0cais"));
    assert!(matches!(format, MarcFormat::Unimarc(Encoding::Iso5426)));
    assert_eq!(title, "Le garçon français");
}

#[test]
fn unimarc_50_is_utf8() {
    let (format, title) = detected(&unimarc("50      ", "Le garçon français".as_bytes()));
    assert!(matches!(format, MarcFormat::Unimarc(Encoding::Utf8)));
    assert_eq!(title, "Le garçon français");
}

#[test]
fn unimarc_declared_iso5426_but_utf8_bytes() {
    let (format, title) = detected(&unimarc("0103    ", "Été".as_bytes()));
    assert!(matches!(format, MarcFormat::Unimarc(Encoding::Utf8)));
    assert_eq!(title, "Été");
}

#[test]
fn unimarc_declared_utf8_but_iso5426_bytes() {
    let (format, title) = detected(&unimarc("50      ", b"\xC2Et\xC2e"));
    assert!(matches!(format, MarcFormat::Unimarc(Encoding::Iso5426)));
    assert_eq!(title, "Été");
}

#[test]
fn unimarc_without_100_sniffs_bytes() {
    let bytes = iso2709(b' ', &[(b"200", b"\x1FaNo\xC9el")]);
    let (format, title) = detected(&bytes);
    assert!(matches!(format, MarcFormat::Unimarc(Encoding::Iso5426)));
    assert_eq!(title, "Noël");
}

#[test]
fn marc21_leader_blank_is_marc8() {
    let bytes = iso2709(b' ', &[(b"245", b"\x1FaFran\xF0cois")]);
    let (format, title) = detected(&bytes);
    assert!(matches!(format, MarcFormat::Marc21(Encoding::Marc8)));
    assert_eq!(title, "François");
}

#[test]
fn marc21_leader_a_is_utf8() {
    let bytes = iso2709(b'a', &[(b"245", "\x1FaFrançois".as_bytes())]);
    let (format, title) = detected(&bytes);
    assert!(matches!(format, MarcFormat::Marc21(Encoding::Utf8)));
    assert_eq!(title, "François");
}

#[test]
fn marc21_declared_marc8_but_utf8_bytes() {
    let bytes = iso2709(b' ', &[(b"245", "\x1FaFrançois".as_bytes())]);
    let (format, title) = detected(&bytes);
    assert!(matches!(format, MarcFormat::Marc21(Encoding::Utf8)));
    assert_eq!(title, "François");
}

#[test]
fn override_wins_over_detection() {
    let bytes = unimarc("0103    ", "Été".as_bytes());
    let (format, _) = detect_with(&bytes, Some(Encoding::Iso5426));
    assert!(matches!(format, MarcFormat::Unimarc(Encoding::Iso5426)));
}

#[test]
fn unimarc_export_writes_0103_for_iso5426() {
    let (_, record) = detect_with(&unimarc("50      ", "Le garçon".as_bytes()), None);
    let out = MarcFormat::Unimarc(Encoding::Iso5426).to_raw(&record).unwrap();
    assert!(out.data().windows(4).any(|w| w == b"0103"), "100$a/26-29 = 0103");
    assert!(out.data().windows(2).any(|w| w == b"\xD0c"), "ç written as cedilla + c");
    let (format, title) = detected(out.data());
    assert!(matches!(format, MarcFormat::Unimarc(Encoding::Iso5426)));
    assert_eq!(title, "Le garçon");
}
