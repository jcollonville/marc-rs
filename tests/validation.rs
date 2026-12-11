use marc_rs::{MarcReader, Record};

fn parse(xml_body: &str) -> Record {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<collection xmlns="http://www.loc.gov/MARC21/slim"><record>{}</record></collection>"#,
        xml_body
    );
    let reader = MarcReader::from_xml(xml.as_bytes()).unwrap();
    reader.into_records().unwrap().remove(0)
}

#[test]
fn complete_record_is_valid() {
    let rec = parse(
        r#"<leader>00000nam a2200000 a 4500</leader>
        <controlfield tag="001">REC001</controlfield>
        <controlfield tag="008">210101s2021    fr            000 0 fre d</controlfield>
        <datafield tag="245" ind1="1" ind2="0"><subfield code="a">Title</subfield></datafield>"#,
    );
    assert!(rec.valid, "{}", rec.validation_report());
    assert!(rec.validation_issues.is_empty());
}

#[test]
fn missing_mandatory_245_is_reported() {
    let rec = parse(
        r#"<leader>00000nam a2200000 a 4500</leader>
        <controlfield tag="001">REC001</controlfield>
        <controlfield tag="008">210101s2021    fr            000 0 fre d</controlfield>"#,
    );
    assert!(!rec.valid);
    assert!(
        rec.validation_issues.iter().any(|i| i.tag == "245" && i.pattern.is_empty()),
        "expected a missing-mandatory issue for 245, got {:?}",
        rec.validation_issues
    );
    assert!(rec.validation_report().contains("245"));
}

#[test]
fn invalid_isbn_pattern_is_reported() {
    let rec = parse(
        r#"<leader>00000nam a2200000 a 4500</leader>
        <controlfield tag="001">REC001</controlfield>
        <controlfield tag="008">210101s2021    fr            000 0 fre d</controlfield>
        <datafield tag="020" ind1=" " ind2=" "><subfield code="a">not-an-isbn</subfield></datafield>
        <datafield tag="245" ind1="1" ind2="0"><subfield code="a">Title</subfield></datafield>"#,
    );
    assert!(!rec.valid);
    assert!(
        rec.validation_issues.iter().any(|i| i.tag == "020" && !i.pattern.is_empty()),
        "expected a pattern issue for 020, got {:?}",
        rec.validation_issues
    );
}
