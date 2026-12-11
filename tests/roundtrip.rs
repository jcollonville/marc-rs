use marc_rs::record::{Agent, MarcPaths, Person};
use marc_rs::{Encoding, MarcFormat, MarcReader, Record};

fn roundtrip_marc21(rec: &Record) -> Record {
    let format = MarcFormat::Marc21(Encoding::Utf8);
    let raw = format.to_raw(rec).expect("to_raw");
    let reader = MarcReader::from_binary(raw.data().to_vec());
    let mut recs = reader.into_records().expect("into_records");
    assert_eq!(recs.len(), 1);
    recs.remove(0)
}

#[test]
fn roundtrip_basic_title_and_author() {
    let mut rec = Record::default();
    rec.marc_set("description.title.main", "Guerre et Paix");
    rec.marc_set("description.title.subtitle", "roman");
    rec.responsibility.main_entry = Some(Agent::Person(Person {
        name: "Tolstoy".into(),
        forename: None,
        dates: None,
        numeration: None,
        titles_associated: None,
        fuller_form: None,
        relator: None,
    }));
    let out = roundtrip_marc21(&rec);
    assert_eq!(out.title_main(), Some("Guerre et Paix"));
    assert_eq!(out.description.title.as_ref().unwrap().subtitle.as_deref(), Some("roman"));
    match out.responsibility.main_entry.as_ref().unwrap() {
        Agent::Person(p) => assert_eq!(p.name, "Tolstoy"),
        other => panic!("expected person, got {:?}", other),
    }
}

#[test]
fn roundtrip_isbn_and_languages() {
    let mut rec = Record::default();
    rec.marc_set("identification.isbn.value", "978-0-13-110362-7");
    rec.marc_set("coded.languages", "fre");
    rec.marc_set("coded.languages", "eng");
    let out = roundtrip_marc21(&rec);
    assert_eq!(out.identification.isbn.len(), 1);
    assert_eq!(out.identification.isbn[0].value, "978-0-13-110362-7");
    assert_eq!(out.coded.languages.len(), 2);
}

#[test]
fn roundtrip_all_record_types_marc21() {
    let cases = [
        ('a', "languageMaterial"),
        ('c', "notatedMusic"),
        ('d', "manuscriptMusic"),
        ('e', "printedCartographic"),
        ('f', "manuscriptCartographic"),
        ('g', "projectedOrVideo"),
        ('i', "nonMusicalSound"),
        ('j', "musicalSound"),
        ('k', "graphicTwoDimensional"),
        ('m', "electronicResource"),
        ('o', "multimediaKit"),
        ('p', "mixedMaterials"),
        ('r', "objectThreeDimensional"),
        ('t', "manuscriptText"),
    ];
    for (code, expected) in cases {
        let mut rec = Record::default();
        rec.marc_set("description.title.main", "T");
        let format = MarcFormat::Marc21(Encoding::Utf8);
        let raw = format.to_raw(&rec).unwrap();
        let mut bytes = raw.data().to_vec();
        bytes[6] = code as u8;
        let reader = MarcReader::from_binary(bytes);
        let parsed = reader.into_records().unwrap().remove(0);
        let got = serde_json::to_value(&parsed.leader.record_type).unwrap();
        assert_eq!(got, serde_json::json!(expected), "leader/06 '{}'", code);
    }
}
