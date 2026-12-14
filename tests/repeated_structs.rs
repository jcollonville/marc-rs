//! Repeated fields mapped to `Vec<Struct>`: one occurrence of a tag makes exactly
//! one element, and writing reads each subfield from its own element.

use marc_rs::record::{Isbn, Item, Publication, Title};
use marc_rs::{Encoding, MarcFormat, MarcReader, Record};

fn rt(rec: &Record, format: MarcFormat) -> Record {
    let raw = format.to_raw(rec).expect("to_raw");
    let mut recs = MarcReader::from_binary(raw.data().to_vec()).into_records().expect("into_records");
    assert_eq!(recs.len(), 1);
    recs.remove(0)
}

fn base() -> Record {
    let mut rec = Record::default();
    rec.description.title = Some(Title {
        main: "T".into(),
        ..Default::default()
    });
    rec
}

fn item(library: Option<&str>, barcode: Option<&str>) -> Item {
    Item {
        library: library.map(Into::into),
        barcode: barcode.map(Into::into),
        ..Default::default()
    }
}

fn formats() -> [MarcFormat; 2] {
    [MarcFormat::Unimarc(Encoding::Utf8), MarcFormat::Marc21(Encoding::Utf8)]
}

#[test]
fn optional_values_stay_on_their_element() {
    for format in formats() {
        let mut rec = base();
        rec.local.items = vec![item(Some("A"), Some("111")), item(Some("B"), None), item(Some("C"), Some("333"))];
        let out = rt(&rec, format);
        let got: Vec<_> = out.local.items.iter().map(|i| (i.library.as_deref(), i.barcode.as_deref())).collect();
        assert_eq!(got, vec![(Some("A"), Some("111")), (Some("B"), None), (Some("C"), Some("333"))], "{:?}", format);
    }
}

#[test]
fn element_without_first_field_is_kept() {
    for format in formats() {
        let mut rec = base();
        rec.local.items = vec![item(Some("A"), Some("111")), item(None, Some("222"))];
        let out = rt(&rec, format);
        let got: Vec<_> = out.local.items.iter().map(|i| (i.library.as_deref(), i.barcode.as_deref())).collect();
        assert_eq!(got, vec![(Some("A"), Some("111")), (None, Some("222"))], "{:?}", format);
    }
}

#[test]
fn element_without_first_field_as_only_occurrence() {
    let mut rec = base();
    rec.description.publication = vec![Publication {
        publisher: Some("Gallimard".into()),
        ..Default::default()
    }];
    let out = rt(&rec, MarcFormat::Unimarc(Encoding::Utf8));
    assert_eq!(out.description.publication.len(), 1, "{:?}", out.description.publication);
    assert_eq!(out.description.publication[0].place, None);
    assert_eq!(out.description.publication[0].publisher.as_deref(), Some("Gallimard"));
}

#[test]
fn rejected_first_value_does_not_merge_into_previous_element() {
    let mut rec = base();
    rec.identification.isbn = vec![
        Isbn {
            value: "978-2-07-036024-5".into(),
            qualifying: Some("broché".into()),
        },
        Isbn {
            value: "not an isbn".into(),
            qualifying: Some("relié".into()),
        },
    ];
    let out = rt(&rec, MarcFormat::Unimarc(Encoding::Utf8));
    assert!(!out.valid, "the invalid ISBN must be reported");
    assert_eq!(out.identification.isbn.len(), 2, "{:?}", out.identification.isbn);
    assert_eq!(out.identification.isbn[0].value, "978-2-07-036024-5");
    assert_eq!(out.identification.isbn[0].qualifying.as_deref(), Some("broché"));
    assert_eq!(out.identification.isbn[1].value, "");
    assert_eq!(out.identification.isbn[1].qualifying.as_deref(), Some("relié"));
}
