use marc_rs::{Encoding, MarcFormat, MarcReader, Record};

const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim">
  <record>
    <leader>00000nam a2200000 a 4500</leader>
    <controlfield tag="001">REC001</controlfield>
    <datafield tag="100" ind1=" " ind2=" ">
      <subfield code="a">20210101123456.0</subfield>
    </datafield>
    <datafield tag="101" ind1="0" ind2=" ">
      <subfield code="a">fre</subfield>
      <subfield code="c">rus</subfield>
    </datafield>
    <datafield tag="102" ind1=" " ind2=" ">
      <subfield code="a">FR</subfield>
    </datafield>
    <datafield tag="010" ind1=" " ind2=" ">
      <subfield code="a">978-0-13-110362-7</subfield>
    </datafield>
    <datafield tag="200" ind1="1" ind2=" ">
      <subfield code="a">Guerre et Paix</subfield>
      <subfield code="e">roman</subfield>
      <subfield code="f">Tolstoy</subfield>
    </datafield>
    <datafield tag="510" ind1=" " ind2=" ">
      <subfield code="a">War and Peace</subfield>
    </datafield>
    <datafield tag="517" ind1=" " ind2=" ">
      <subfield code="a">Variant title</subfield>
    </datafield>
    <datafield tag="035" ind1=" " ind2=" ">
      <subfield code="a">(OCoLC)12345</subfield>
    </datafield>
    <datafield tag="071" ind1=" " ind2=" ">
      <subfield code="a">PN-123</subfield>
    </datafield>
    <datafield tag="210" ind1=" " ind2=" ">
      <subfield code="a">Paris</subfield>
      <subfield code="c">Gallimard</subfield>
      <subfield code="d">2021</subfield>
    </datafield>
    <datafield tag="225" ind1=" " ind2=" ">
      <subfield code="a">Collection classique</subfield>
      <subfield code="v">vol. 3</subfield>
      <subfield code="x">1234-5678</subfield>
    </datafield>
    <datafield tag="300" ind1=" " ind2=" ">
      <subfield code="a">A general note</subfield>
    </datafield>
    <datafield tag="606" ind1=" " ind2=" ">
      <subfield code="a">Histoire</subfield>
    </datafield>
    <datafield tag="676" ind1=" " ind2=" ">
      <subfield code="a">843.7</subfield>
    </datafield>
    <datafield tag="700" ind1=" " ind2=" ">
      <subfield code="a">Tolstoy</subfield>
      <subfield code="f">1828-1910</subfield>
    </datafield>
    <datafield tag="410" ind1=" " ind2=" ">
      <subfield code="0">PARENT123</subfield>
      <subfield code="t">Collection parente</subfield>
    </datafield>
    <datafield tag="801" ind1=" " ind2=" ">
      <subfield code="a">FR</subfield>
      <subfield code="b">BNF</subfield>
      <subfield code="c">20210101</subfield>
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
    let format = MarcFormat::Unimarc(Encoding::Utf8);
    let raw = format.to_raw(rec).unwrap();
    let reader = MarcReader::from_binary(raw.data().to_vec());
    let mut recs = reader.into_records().unwrap();
    recs.remove(0)
}

#[test]
fn unimarc_detected_as_unimarc() {
    let reader = MarcReader::from_xml(SAMPLE.as_bytes()).unwrap();
    assert_eq!(reader.source_format(), marc_rs::FileFormat::Xml);
    let rec = parse_xml();
    assert_eq!(rec.title_main(), Some("Guerre et Paix"));
    assert_eq!(rec.coded.languages.len(), 1);
    assert_eq!(rec.coded.original_languages.len(), 1);
}

#[test]
fn unimarc_parse_serialize_parse_stable() {
    let rec1 = parse_xml();
    assert!(rec1.valid, "issues: {}", rec1.validation_report());
    let rec2 = reparse(&rec1);
    let rec3 = reparse(&rec2);
    assert_eq!(
        serde_json::to_value(&rec2).unwrap(),
        serde_json::to_value(&rec3).unwrap(),
        "UNIMARC record not stable"
    );
    assert_eq!(rec3.title_main(), Some("Guerre et Paix"));
    assert_eq!(rec3.description.series.len(), 1);
    assert_eq!(rec3.indexing.classifications.len(), 1);
    assert_eq!(rec3.local.items.len(), 1);
    // Fields that share a model target must not be written twice.
    assert_eq!(rec3.description.title.as_ref().unwrap().parallel.len(), 1, "parallel titles duplicated");
    assert_eq!(rec3.associated_titles.variant_titles.len(), 1, "variant titles duplicated");
    assert_eq!(rec3.identification.system_control_numbers.len(), 1, "system control numbers duplicated");
    assert_eq!(rec3.identification.publisher_numbers.len(), 1, "publisher numbers duplicated");
    assert_eq!(rec3.links.records.len(), 1, "links duplicated");
}
