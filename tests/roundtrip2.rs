use marc_rs::record::MarcPaths;
use marc_rs::{Encoding, MarcFormat, MarcReader, Record};

fn rt(rec: &Record, format: MarcFormat) -> Record {
    let raw = format.to_raw(rec).expect("to_raw");
    let reader = MarcReader::from_binary(raw.data().to_vec());
    let mut recs = reader.into_records().expect("into_records");
    assert_eq!(recs.len(), 1);
    recs.remove(0)
}

#[test]
fn roundtrip_notes_subjects_classifications_marc21() {
    let mut rec = Record::default();
    rec.marc_set("description.title.main", "T");
    rec.marc_set("notes.items.text", "A general note");
    rec.marc_set("notes.items.note_type", "general");
    rec.marc_set("notes.items.text", "A summary");
    rec.marc_set("notes.items.note_type", "summary");
    rec.marc_set("indexing.subjects.value", "Mathematics");
    rec.marc_set("indexing.subjects.heading_type", "topical");
    rec.marc_set("indexing.classifications.number", "510");
    rec.marc_set("indexing.classifications.scheme", "dewey");

    let out = rt(&rec, MarcFormat::Marc21(Encoding::Utf8));
    assert_eq!(out.notes.items.len(), 2, "notes: {:?}", out.notes.items);
    assert_eq!(out.notes.items[0].text, "A general note");
    assert_eq!(out.notes.items[1].text, "A summary");
    assert_eq!(out.indexing.subjects.len(), 1, "subjects: {:?}", out.indexing.subjects);
    assert_eq!(out.indexing.classifications.len(), 1, "classif: {:?}", out.indexing.classifications);
}

#[test]
fn roundtrip_series_links_items_marc21() {
    let mut rec = Record::default();
    rec.marc_set("description.title.main", "T");
    rec.marc_set("description.series.title", "Collection");
    rec.marc_set("description.series.volume", "vol. 3");
    rec.marc_set("description.series.issn", "1234-5678");
    rec.marc_set("links.records.identifier", "REC123");
    rec.marc_set("links.records.title", "Parent");
    rec.marc_set("links.records.link_type", "isPartOf");
    rec.marc_set("local.items.library", "MAIN");
    rec.marc_set("local.items.barcode", "BC123");
    rec.marc_set("international.electronic_locations.uri", "https://example.org/x");

    let out = rt(&rec, MarcFormat::Marc21(Encoding::Utf8));
    assert_eq!(out.description.series.len(), 1, "series: {:?}", out.description.series);
    assert_eq!(out.links.records.len(), 1, "links: {:?}", out.links.records);
    assert_eq!(out.local.items.len(), 1, "items: {:?}", out.local.items);
    assert_eq!(out.local.items[0].barcode.as_deref(), Some("BC123"));
    assert_eq!(out.international.electronic_locations.len(), 1, "eloc: {:?}", out.international.electronic_locations);
}

#[test]
fn roundtrip_notes_subjects_unimarc() {
    let mut rec = Record::default();
    rec.marc_set("description.title.main", "T");
    rec.marc_set("notes.items.text", "A general note");
    rec.marc_set("notes.items.note_type", "general");
    rec.marc_set("indexing.subjects.value", "Mathematics");
    rec.marc_set("indexing.subjects.heading_type", "topical");

    let out = rt(&rec, MarcFormat::Unimarc(Encoding::Utf8));
    assert_eq!(out.notes.items.len(), 1, "notes: {:?}", out.notes.items);
    assert_eq!(out.indexing.subjects.len(), 1, "subjects: {:?}", out.indexing.subjects);
}

#[test]
fn json_serialization_roundtrip() {
    let mut rec = Record::default();
    rec.marc_set("description.title.main", "T");
    rec.marc_set("coded.languages", "fre");
    rec.marc_set("notes.items.text", "note");
    rec.marc_set("notes.items.note_type", "general");
    let json = serde_json::to_string(&rec).unwrap();
    let back: Record = serde_json::from_str(&json).unwrap();
    assert_eq!(back.title_main(), Some("T"));
    assert_eq!(back.coded.languages.len(), 1);
    assert_eq!(back.notes.items.len(), 1);
}
