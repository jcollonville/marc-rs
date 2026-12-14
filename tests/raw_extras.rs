//! Writing back to the source format keeps tag order, read indicators and
//! fields the dictionary does not describe.

use marc_rs::record::{Item, RawExtraField, RawExtras, RawSubfield, Title};
use marc_rs::{Encoding, MarcFormat, MarcReader, Record};

fn write(rec: &Record, format: MarcFormat) -> Vec<u8> {
    format.to_raw(rec).expect("to_raw").data().to_vec()
}

fn read(data: Vec<u8>) -> Record {
    let mut recs = MarcReader::from_binary(data).into_records().expect("into_records");
    assert_eq!(recs.len(), 1);
    recs.remove(0)
}

/// (tag, indicators or "" for a control field) in directory order.
fn fields(data: &[u8]) -> Vec<(String, String)> {
    let base: usize = std::str::from_utf8(&data[12..17]).unwrap().parse().unwrap();
    let mut out = Vec::new();
    let mut p = 24;
    while data[p] != 0x1E {
        let tag = String::from_utf8_lossy(&data[p..p + 3]).into_owned();
        let offset: usize = std::str::from_utf8(&data[p + 7..p + 12]).unwrap().parse().unwrap();
        let inds = if tag.starts_with("00") {
            String::new()
        } else {
            String::from_utf8_lossy(&data[base + offset..base + offset + 2]).into_owned()
        };
        out.push((tag, inds));
        p += 12;
    }
    out
}

/// Overwrites the indicators of the `n`-th occurrence of `tag`.
fn set_indicators(data: &mut [u8], tag: &str, n: usize, inds: &[u8; 2]) {
    let base: usize = std::str::from_utf8(&data[12..17]).unwrap().parse().unwrap();
    let mut p = 24;
    let mut seen = 0;
    while data[p] != 0x1E {
        if &data[p..p + 3] == tag.as_bytes() {
            if seen == n {
                let offset: usize = std::str::from_utf8(&data[p + 7..p + 12]).unwrap().parse().unwrap();
                data[base + offset..base + offset + 2].copy_from_slice(inds);
                return;
            }
            seen += 1;
        }
        p += 12;
    }
    panic!("no occurrence {} of {}", n, tag);
}

fn base() -> Record {
    let mut rec = Record::default();
    rec.identification.record_id = Some("REC1".into());
    rec.description.title = Some(Title {
        main: "T".into(),
        ..Default::default()
    });
    rec.local.items = vec![
        Item {
            library: Some("A".into()),
            ..Default::default()
        },
        Item {
            library: Some("B".into()),
            ..Default::default()
        },
    ];
    rec
}

fn undescribed() -> RawExtras {
    RawExtras {
        format: "unimarc".into(),
        fields: vec![
            RawExtraField::Data {
                tag: "999".into(),
                indicators: "1 ".into(),
                subfields: vec![RawSubfield { code: 'a', value: "local é".into() }],
            },
            RawExtraField::Control {
                tag: "009".into(),
                value: "ctl".into(),
            },
        ],
        ..Default::default()
    }
}

#[test]
fn tags_are_written_in_order() {
    for format in [MarcFormat::Unimarc(Encoding::Utf8), MarcFormat::Marc21(Encoding::Utf8)] {
        let tags: Vec<String> = fields(&write(&base(), format)).into_iter().map(|(t, _)| t).collect();
        let mut sorted = tags.clone();
        sorted.sort();
        assert_eq!(tags, sorted, "{:?}", format);
        assert_eq!(tags.first().map(String::as_str), Some("001"));
    }
}

#[test]
fn undescribed_fields_survive_a_round_trip() {
    let unimarc = MarcFormat::Unimarc(Encoding::Utf8);
    let mut rec = base();
    rec.raw_extras = Some(undescribed());
    let data = write(&rec, unimarc);
    let f = fields(&data);
    assert!(f.contains(&("999".into(), "1 ".into())), "{:?}", f);
    assert_eq!(f.iter().position(|(t, _)| t == "009"), Some(1), "{:?}", f);

    let out = read(data);
    let extras = out.raw_extras.expect("extras kept");
    assert_eq!(extras.format, "unimarc");
    assert_eq!(extras.fields, {
        let mut e = undescribed().fields;
        e.reverse(); // read back in tag order: 009 before 999
        e
    });
}

#[test]
fn undescribed_fields_are_not_written_to_another_format() {
    let mut rec = base();
    rec.raw_extras = Some(undescribed());
    let f = fields(&write(&rec, MarcFormat::Marc21(Encoding::Utf8)));
    assert!(!f.iter().any(|(t, _)| t == "999" || t == "009"), "{:?}", f);
}

#[test]
fn read_indicators_are_written_back() {
    let unimarc = MarcFormat::Unimarc(Encoding::Utf8);
    let mut data = write(&base(), unimarc);
    set_indicators(&mut data, "200", 0, b"0 ");
    set_indicators(&mut data, "995", 1, b"12");

    let rec = read(data);
    let f = fields(&write(&rec, unimarc));
    let inds = |tag: &str| f.iter().filter(|(t, _)| t == tag).map(|(_, i)| i.clone()).collect::<Vec<_>>();
    assert_eq!(inds("200"), vec!["0 "]);
    assert_eq!(inds("995"), vec!["  ", "12"]);
}

#[test]
fn indicators_fall_back_to_the_dictionary_when_occurrences_change() {
    let unimarc = MarcFormat::Unimarc(Encoding::Utf8);
    let mut data = write(&base(), unimarc);
    set_indicators(&mut data, "995", 1, b"12");

    let mut rec = read(data);
    rec.local.items.remove(0);
    let f = fields(&write(&rec, unimarc));
    let inds: Vec<_> = f.iter().filter(|(t, _)| t == "995").map(|(_, i)| i.clone()).collect();
    assert_eq!(inds, vec!["  "], "a stale indicator must not move to another item");
}

const UNIMARC_TWO_ITEMS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim"><record>
  <leader>00000nam a2200000 a 4500</leader>
  <controlfield tag="001">REC1</controlfield>
  <datafield tag="200" ind1="1" ind2=" "><subfield code="a">Titre</subfield></datafield>
  <datafield tag="995" ind1=" " ind2=" "><subfield code="a">A</subfield></datafield>
  <datafield tag="995" ind1=" " ind2=" "><subfield code="a">B</subfield><subfield code="9">local</subfield></datafield>
</record></collection>"#;

#[test]
fn unmapped_subfield_stays_on_its_occurrence() {
    let unimarc = MarcFormat::Unimarc(Encoding::Utf8);
    let rec = MarcReader::from_xml(UNIMARC_TWO_ITEMS.as_bytes()).unwrap().into_records().unwrap().remove(0);
    let data = write(&rec, unimarc);
    let base: usize = std::str::from_utf8(&data[12..17]).unwrap().parse().unwrap();
    let mut items = Vec::new();
    let mut p = 24;
    while data[p] != 0x1E {
        if &data[p..p + 3] == b"995" {
            let len: usize = std::str::from_utf8(&data[p + 3..p + 7]).unwrap().parse().unwrap();
            let off: usize = std::str::from_utf8(&data[p + 7..p + 12]).unwrap().parse().unwrap();
            items.push(String::from_utf8_lossy(&data[base + off + 2..base + off + len - 1]).replace('\u{1f}', "$"));
        }
        p += 12;
    }
    assert_eq!(items, vec!["$aA", "$aB$9local"]);
}
