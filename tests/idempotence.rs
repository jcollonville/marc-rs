use marc_rs::{Encoding, MarcFormat, MarcReader, Record};

const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim">
  <record>
    <leader>00000nam a2200000 a 4500</leader>
    <controlfield tag="001">REC001</controlfield>
    <controlfield tag="003">DLC</controlfield>
    <controlfield tag="008">210101s2021    fr            000 0 fre d</controlfield>
    <datafield tag="010" ind1=" " ind2=" ">
      <subfield code="a">  2021001234</subfield>
    </datafield>
    <datafield tag="020" ind1=" " ind2=" ">
      <subfield code="a">978-0-13-110362-7</subfield>
      <subfield code="q">hardcover</subfield>
    </datafield>
    <datafield tag="041" ind1="0" ind2=" ">
      <subfield code="a">fre</subfield>
      <subfield code="a">eng</subfield>
      <subfield code="h">rus</subfield>
    </datafield>
    <datafield tag="100" ind1="1" ind2=" ">
      <subfield code="a">Tolstoy</subfield>
      <subfield code="d">1828-1910</subfield>
      <subfield code="e">author</subfield>
    </datafield>
    <datafield tag="245" ind1="1" ind2="0">
      <subfield code="a">Guerre et Paix</subfield>
      <subfield code="b">roman</subfield>
      <subfield code="c">Tolstoy</subfield>
    </datafield>
    <datafield tag="260" ind1=" " ind2=" ">
      <subfield code="a">Paris</subfield>
      <subfield code="b">Gallimard</subfield>
      <subfield code="c">2021</subfield>
    </datafield>
    <datafield tag="300" ind1=" " ind2=" ">
      <subfield code="a">1200 p.</subfield>
      <subfield code="c">21 cm</subfield>
    </datafield>
    <datafield tag="490" ind1="0" ind2=" ">
      <subfield code="a">Collection classique</subfield>
      <subfield code="v">vol. 3</subfield>
      <subfield code="x">1234-5678</subfield>
    </datafield>
    <datafield tag="500" ind1=" " ind2=" ">
      <subfield code="a">A general note</subfield>
    </datafield>
    <datafield tag="520" ind1=" " ind2=" ">
      <subfield code="a">A summary of the work</subfield>
    </datafield>
    <datafield tag="650" ind1=" " ind2="0">
      <subfield code="a">Histoire</subfield>
    </datafield>
    <datafield tag="082" ind1="0" ind2="0">
      <subfield code="a">843.7</subfield>
    </datafield>
    <datafield tag="700" ind1="1" ind2=" ">
      <subfield code="a">Dupont</subfield>
      <subfield code="d">1900-1980</subfield>
    </datafield>
    <datafield tag="773" ind1="0" ind2=" ">
      <subfield code="w">PARENT123</subfield>
      <subfield code="t">Parent work</subfield>
    </datafield>
    <datafield tag="856" ind1="4" ind2="0">
      <subfield code="u">https://example.org/guerre</subfield>
      <subfield code="z">Online</subfield>
    </datafield>
    <datafield tag="995" ind1=" " ind2=" ">
      <subfield code="a">MAIN</subfield>
      <subfield code="f">BC123</subfield>
    </datafield>
  </record>
</collection>"#;

fn parse_xml() -> Record {
    let reader = MarcReader::from_xml(SAMPLE.as_bytes()).unwrap();
    let mut recs = reader.into_records().unwrap();
    recs.remove(0)
}

fn reparse(rec: &Record) -> Record {
    let format = MarcFormat::Marc21(Encoding::Utf8);
    let raw = format.to_raw(rec).unwrap();
    let reader = MarcReader::from_binary(raw.data().to_vec());
    let mut recs = reader.into_records().unwrap();
    recs.remove(0)
}

#[test]
fn parse_serialize_parse_is_stable() {
    let rec1 = parse_xml();
    assert_eq!(rec1.title_main(), Some("Guerre et Paix"));
    let rec2 = reparse(&rec1);
    // `date_entered_on_file` (008/00-05) is intentionally read-only
    // (`reverse: false`), so the first serialization drops it. From the
    // second cycle onwards the record must be a fixed point.
    let rec3 = reparse(&rec2);

    let j2 = serde_json::to_value(&rec2).unwrap();
    let j3 = serde_json::to_value(&rec3).unwrap();
    assert_eq!(j2, j3, "record not stable across parse->serialize->parse");
}

#[test]
fn reparse_has_no_validation_issues() {
    let rec1 = parse_xml();
    assert!(rec1.valid, "issues: {}", rec1.validation_report());
    let rec2 = reparse(&rec1);
    assert!(rec2.valid, "issues after reparse: {}", rec2.validation_report());
}

#[test]
fn languages_not_duplicated() {
    let rec = parse_xml();
    assert_eq!(rec.coded.languages.len(), 2, "languages: {:?}", rec.coded.languages);
}
