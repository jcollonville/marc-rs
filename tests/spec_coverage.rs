//! Total specification coverage: fields listed but not mapped, and subfields
//! of mapped fields that no binding consumes, must survive a round-trip.

use marc_rs::{Encoding, MarcFormat, MarcReader, Record};

/// One raw field: `(tag, ind1, ind2, subfields)` (`ind1`/`ind2` empty for control).
type RawDump = (String, String, String, Vec<(char, String)>);

fn dump(data: &[u8]) -> Vec<RawDump> {
    let base: usize = std::str::from_utf8(&data[12..17]).unwrap().trim().parse().unwrap();
    let mut out = Vec::new();
    let mut p = 24;
    while data[p] != 0x1E {
        let tag = String::from_utf8_lossy(&data[p..p + 3]).into_owned();
        let len: usize = std::str::from_utf8(&data[p + 3..p + 7]).unwrap().trim().parse().unwrap();
        let off: usize = std::str::from_utf8(&data[p + 7..p + 12]).unwrap().trim().parse().unwrap();
        let field = &data[base + off..base + off + len];
        let field = if field.last() == Some(&0x1E) { &field[..field.len() - 1] } else { field };
        if tag.starts_with("00") {
            out.push((tag, String::new(), String::new(), vec![]));
        } else {
            let mut subfields = Vec::new();
            let mut q = 2;
            while q < field.len() {
                if field[q] == 0x1F {
                    let code = field[q + 1] as char;
                    let start = q + 2;
                    let mut end = start;
                    while end < field.len() && field[end] != 0x1F && field[end] != 0x1E {
                        end += 1;
                    }
                    subfields.push((code, String::from_utf8_lossy(&field[start..end]).into_owned()));
                    q = end;
                } else {
                    q += 1;
                }
            }
            out.push((tag, (field[0] as char).to_string(), (field[1] as char).to_string(), subfields));
        }
        p += 12;
    }
    out
}

fn has(dump: &[RawDump], tag: &str, code: char, value: &str) -> bool {
    dump.iter()
        .any(|(t, _, _, sf)| t == tag && sf.iter().any(|(c, v)| *c == code && v == value))
}

const MARC21: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim"><record>
  <leader>00000nam a2200000 a 4500</leader>
  <controlfield tag="001">REC1</controlfield>
  <controlfield tag="008">210101s2021    fr            000 0 fre d</controlfield>
  <datafield tag="245" ind1="1" ind2="0"><subfield code="a">Title</subfield><subfield code="f">2020-2021</subfield></datafield>
  <datafield tag="340" ind1=" " ind2=" "><subfield code="a">paper</subfield><subfield code="b">raster</subfield></datafield>
  <datafield tag="886" ind1=" " ind2=" "><subfield code="2">marc</subfield><subfield code="a">FMT</subfield><subfield code="b">data</subfield></datafield>
</record></collection>"#;

const UNIMARC: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim"><record>
  <leader>00000nam a2200000 a 4500</leader>
  <controlfield tag="001">REC1</controlfield>
  <datafield tag="200" ind1="1" ind2=" "><subfield code="a">Titre</subfield><subfield code="z">note libre</subfield></datafield>
  <datafield tag="316" ind1=" " ind2=" "><subfield code="a">Note de reliure</subfield></datafield>
  <datafield tag="801" ind1=" " ind2=" "><subfield code="a">FR</subfield><subfield code="b">BNF</subfield></datafield>
</record></collection>"#;

fn reparse(out: &[u8]) -> Record {
    MarcReader::from_binary(out.to_vec()).into_records().unwrap().remove(0)
}

#[test]
fn marc21_unlisted_subfields_and_zones_survive() {
    let format = MarcFormat::Marc21(Encoding::Utf8);
    let reader = MarcReader::from_xml(MARC21.as_bytes()).unwrap();
    let rec = reader.into_records().unwrap().remove(0);
    let raw = format.to_raw(&rec).unwrap();
    let after = dump(raw.data());

    // The unmodeled content is carried through the written record.
    assert!(has(&after, "340", 'a', "paper"), "{:?}", after);
    assert!(has(&after, "886", 'a', "FMT"), "{:?}", after);
    assert!(has(&after, "245", 'f', "2020-2021"), "{:?}", after);

    // And it is captured again when the record is read back.
    let reparsed = reparse(raw.data());
    let extras = reparsed.raw_extras.expect("raw_extras present");
    assert!(extras.unmapped_subfields.contains_key("340"), "{:?}", extras.unmapped_subfields);
    assert!(extras.unmapped_subfields.contains_key("245"), "{:?}", extras.unmapped_subfields);
}

#[test]
fn listed_zone_multiple_occurrences_keep_indicators() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim"><record>
  <leader>00000nam a2200000 a 4500</leader>
  <controlfield tag="001">REC1</controlfield>
  <controlfield tag="008">210101s2021    fr            000 0 fre d</controlfield>
  <datafield tag="245" ind1="1" ind2="0"><subfield code="a">Title</subfield></datafield>
  <datafield tag="340" ind1=" " ind2=" "><subfield code="a">one</subfield></datafield>
  <datafield tag="340" ind1="1" ind2="0"><subfield code="a">two</subfield></datafield>
</record></collection>"#;
    let format = MarcFormat::Marc21(Encoding::Utf8);
    let rec = MarcReader::from_xml(xml.as_bytes()).unwrap().into_records().unwrap().remove(0);
    let raw = format.to_raw(&rec).unwrap();
    let after = dump(raw.data());
    let inds: Vec<String> = after
        .iter()
        .filter(|(t, ..)| t == "340")
        .map(|(_, i1, i2, _)| format!("{i1}{i2}"))
        .collect();
    assert_eq!(inds, vec!["  ", "10"], "{:?}", after);
}

#[test]
fn unimarc_unlisted_subfields_and_zones_survive() {
    let format = MarcFormat::Unimarc(Encoding::Utf8);
    let reader = MarcReader::from_xml(UNIMARC.as_bytes()).unwrap();
    let rec = reader.into_records().unwrap().remove(0);
    let out = format.to_raw(&rec).unwrap().data().to_vec();
    let after = dump(&out);

    assert!(has(&after, "316", 'a', "Note de reliure"), "{:?}", after);
    assert!(has(&after, "200", 'z', "note libre"), "{:?}", after);

    let reparsed = reparse(&out);
    let extras = reparsed.raw_extras.expect("raw_extras present");
    assert!(extras.unmapped_subfields.contains_key("316"), "{:?}", extras.unmapped_subfields);
    assert!(extras.unmapped_subfields.contains_key("200"), "{:?}", extras.unmapped_subfields);
}
