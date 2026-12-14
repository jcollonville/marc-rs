//! Translation tables of the dictionaries: codes read and written per format.

use marc_rs::record::{Country, Title};
use marc_rs::{Encoding, MarcFormat, MarcReader, Record};

fn unimarc() -> MarcFormat {
    MarcFormat::Unimarc(Encoding::Utf8)
}

fn marc21() -> MarcFormat {
    MarcFormat::Marc21(Encoding::Utf8)
}

fn write(rec: &Record, format: MarcFormat) -> Vec<u8> {
    format.to_raw(rec).expect("to_raw").data().to_vec()
}

fn read(data: Vec<u8>) -> Record {
    let mut recs = MarcReader::from_binary(data).into_records().expect("into_records");
    assert_eq!(recs.len(), 1);
    recs.remove(0)
}

/// Content of the first occurrence of `tag`, without indicators/terminator.
fn field(data: &[u8], tag: &str) -> Option<String> {
    let base: usize = std::str::from_utf8(&data[12..17]).unwrap().parse().unwrap();
    let mut p = 24;
    while data[p] != 0x1E {
        if &data[p..p + 3] == tag.as_bytes() {
            let len: usize = std::str::from_utf8(&data[p + 3..p + 7]).unwrap().parse().unwrap();
            let off: usize = std::str::from_utf8(&data[p + 7..p + 12]).unwrap().parse().unwrap();
            return Some(String::from_utf8_lossy(&data[base + off..base + off + len - 1]).into_owned());
        }
        p += 12;
    }
    None
}

fn with_country(country: Country) -> Record {
    let mut rec = Record::default();
    rec.description.title = Some(Title {
        main: "T".into(),
        ..Default::default()
    });
    rec.coded.country = Some(country);
    rec
}

/// Writes `raw` as is (an `Other` value has no table entry) and reads it back.
fn read_code(format: MarcFormat, raw: &str) -> Option<Country> {
    read(write(&with_country(Country::Other(raw.into())), format)).coded.country
}

#[test]
fn unimarc_102_uses_iso_3166() {
    assert_eq!(read_code(unimarc(), "AT"), Some(Country::Austria));
    assert_eq!(read_code(unimarc(), "AU"), Some(Country::Australia));
    assert_eq!(read_code(unimarc(), "GB"), Some(Country::UnitedKingdom));
    assert_eq!(read_code(unimarc(), "fr"), Some(Country::France), "matching ignores case");

    let data = write(&with_country(Country::UnitedKingdom), unimarc());
    assert!(field(&data, "102").unwrap().contains("\u{1f}aGB"), "{:?}", field(&data, "102"));
}

#[test]
fn marc21_008_uses_marc_country_codes() {
    assert_eq!(read_code(marc21(), "at"), Some(Country::Australia));
    assert_eq!(read_code(marc21(), "au"), Some(Country::Austria));
    assert_eq!(read_code(marc21(), "xxu"), Some(Country::UnitedStates));
    assert_eq!(read_code(marc21(), "nyu"), Some(Country::Other("nyu".into())), "unknown codes are kept");

    let data = write(&with_country(Country::Germany), marc21());
    assert_eq!(&field(&data, "008").unwrap()[15..18], "gw ");
}

#[test]
fn country_survives_a_format_conversion() {
    let from_unimarc = read(write(&with_country(Country::Austria), unimarc()));
    let to_marc21 = write(&from_unimarc, marc21());
    assert_eq!(&field(&to_marc21, "008").unwrap()[15..18], "au ");
    assert_eq!(read(to_marc21).coded.country, Some(Country::Austria));
}

#[test]
fn marc21_audience_codes_round_trip() {
    use marc_rs::record::TargetAudience;
    for (raw, expected) in [
        ("a", TargetAudience::Preschool),
        ("b", TargetAudience::Primary),
        ("c", TargetAudience::Children),
        ("d", TargetAudience::YoungAdult),
        ("e", TargetAudience::Adult),
        ("f", TargetAudience::Specialized),
        ("g", TargetAudience::General),
        ("j", TargetAudience::Juvenile),
    ] {
        let mut rec = with_country(Country::France);
        rec.coded.target_audience = Some(TargetAudience::Other(raw.into()));
        let read_back = read(write(&rec, marc21()));
        assert_eq!(read_back.coded.target_audience, Some(expected), "008/22 {:?}", raw);
        let data = write(&read_back, marc21());
        assert_eq!(&field(&data, "008").unwrap()[22..23], raw, "008/22 written back");
    }
}

#[test]
fn language_is_written_with_its_canonical_code() {
    use marc_rs::record::Language;
    let mut rec = with_country(Country::France);
    rec.coded.languages = vec![Language::Other("fra".into())];
    let read_back = read(write(&rec, unimarc()));
    assert_eq!(read_back.coded.languages, vec![Language::French]);
    let data = write(&read_back, unimarc());
    assert!(field(&data, "101").unwrap().contains("\u{1f}afre"), "{:?}", field(&data, "101"));
}

#[test]
fn marc21_aft_relator_is_not_a_preface_writer() {
    use marc_rs::record::{Agent, Person, Relator};
    let mut rec = with_country(Country::France);
    rec.responsibility.main_entry = Some(Agent::Person(Person {
        name: "X".into(),
        relator: Some(Relator::Other("aft".into())),
        ..Default::default()
    }));
    match read(write(&rec, marc21())).responsibility.main_entry {
        Some(Agent::Person(p)) => assert_eq!(p.relator, Some(Relator::Other("aft".into()))),
        other => panic!("{:?}", other),
    }
}

#[test]
fn unimarc_686_takes_the_other_classification_schemes() {
    use marc_rs::record::{Classification, ClassificationScheme};
    let mut rec = with_country(Country::France);
    rec.indexing.classifications = vec![
        Classification {
            scheme: ClassificationScheme::Dewey,
            number: "843".into(),
        },
        Classification {
            scheme: ClassificationScheme::Other("cdu-local".into()),
            number: "X12".into(),
        },
    ];
    let data = write(&rec, unimarc());
    assert!(field(&data, "676").unwrap().contains("\u{1f}a843"));
    let f686 = field(&data, "686").expect("686 written");
    assert!(f686.contains("\u{1f}aX12") && f686.contains("\u{1f}2cdu-local"), "{:?}", f686);

    let back = read(data);
    assert_eq!(back.indexing.classifications.len(), 2, "{:?}", back.indexing.classifications);
    assert_eq!(back.indexing.classifications[1].scheme, ClassificationScheme::Other("cdu-local".into()));
}
