use marc_rs::{Encoding, MarcReader};

fn unimarc_xml_with_100a(a_value: &str) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim">
  <record>
    <leader>00000nam a2200000 a 4500</leader>
    <datafield tag="100" ind1=" " ind2=" ">
      <subfield code="a">{}</subfield>
    </datafield>
    <datafield tag="200" ind1="1" ind2=" ">
      <subfield code="a">Titre</subfield>
    </datafield>
  </record>
</collection>"#,
        a_value
    );
    xml.into_bytes()
}

#[test]
fn slice_on_multibyte_does_not_panic() {
    // 33 ASCII bytes, then a 2-byte 'é', then padding so total >= 36 bytes.
    let a_value = format!("{}{}{}", "a".repeat(33), "é", "aa");
    assert_eq!(a_value.len(), 37);
    let xml = unimarc_xml_with_100a(&a_value);
    let reader = MarcReader::from_xml(&xml).expect("xml parse");
    // Should not panic; may drop or produce partial data.
    let recs = reader.into_records().expect("into_records");
    assert_eq!(recs.len(), 1);
}

#[test]
fn iso5426_roundtrip_accents() {
    let original = "Guerre et Paix : édition française";
    let bytes = Encoding::Iso5426.encode(original).expect("encode iso5426");
    let decoded = Encoding::Iso5426.decode(&bytes).expect("decode iso5426");
    assert_eq!(decoded, original);
}

#[test]
fn xml_roundtrip_basic() {
    let xml = unimarc_xml_with_100a("a".repeat(36).as_str());
    let reader = MarcReader::from_xml(&xml).expect("xml parse");
    let recs = reader.into_records().expect("into_records");
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].title_main(), Some("Titre"));
}
