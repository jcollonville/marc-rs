//! Agents go through the generic mapping: the dictionary's `type` selects the
//! variant, `defaults` the responsibility level (UNIMARC 7X1 / 7X2).

use marc_rs::record::{Agent, CorporateBody, Person, ResponsibilityLevel, Title};
use marc_rs::{Encoding, MarcFormat, MarcReader, Record};

fn write(rec: &Record, format: MarcFormat) -> Vec<u8> {
    format.to_raw(rec).expect("to_raw").data().to_vec()
}

fn read(data: Vec<u8>) -> Record {
    let mut recs = MarcReader::from_binary(data).into_records().expect("into_records");
    assert_eq!(recs.len(), 1);
    recs.remove(0)
}

fn tags(data: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut p = 24;
    while data[p] != 0x1E {
        out.push(String::from_utf8_lossy(&data[p..p + 3]).into_owned());
        p += 12;
    }
    out
}

fn count(tags: &[String], tag: &str) -> usize {
    tags.iter().filter(|t| *t == tag).count()
}

fn person(name: &str, level: Option<ResponsibilityLevel>) -> Agent {
    Agent::Person(Person {
        name: name.into(),
        responsibility_level: level,
        ..Default::default()
    })
}

fn corporate(name: &str) -> Agent {
    Agent::CorporateBody(CorporateBody {
        name: name.into(),
        ..Default::default()
    })
}

fn base() -> Record {
    let mut rec = Record::default();
    rec.description.title = Some(Title {
        main: "T".into(),
        ..Default::default()
    });
    rec
}

fn level(agent: &Agent) -> Option<&ResponsibilityLevel> {
    match agent {
        Agent::Person(p) => p.responsibility_level.as_ref(),
        Agent::CorporateBody(c) => c.responsibility_level.as_ref(),
        Agent::Meeting(m) => m.responsibility_level.as_ref(),
    }
}

#[test]
fn unimarc_701_and_702_are_kept_apart() {
    let unimarc = MarcFormat::Unimarc(Encoding::Utf8);
    let mut rec = base();
    rec.responsibility.added_entries = vec![person("Coauteur", Some(ResponsibilityLevel::Alternative)), person("Traducteur", Some(ResponsibilityLevel::Secondary))];
    let data = write(&rec, unimarc);
    let t = tags(&data);
    assert_eq!((count(&t, "701"), count(&t, "702")), (1, 1), "{:?}", t);

    let out = read(data);
    let got: Vec<_> = out.responsibility.added_entries.iter().map(|a| (a.name().to_string(), level(a).cloned())).collect();
    assert_eq!(
        got,
        vec![
            ("Coauteur".to_string(), Some(ResponsibilityLevel::Alternative)),
            ("Traducteur".to_string(), Some(ResponsibilityLevel::Secondary)),
        ]
    );
}

#[test]
fn unimarc_agent_without_level_goes_to_fallback_only() {
    let unimarc = MarcFormat::Unimarc(Encoding::Utf8);
    let mut rec = base();
    rec.responsibility.added_entries = vec![person("Dupont", None), corporate("Société")];
    let t = tags(&write(&rec, unimarc));
    assert_eq!((count(&t, "701"), count(&t, "702")), (1, 0), "{:?}", t);
    assert_eq!((count(&t, "711"), count(&t, "712")), (1, 0), "{:?}", t);
}

#[test]
fn marc21_writes_every_added_entry_once_by_kind() {
    let marc21 = MarcFormat::Marc21(Encoding::Utf8);
    let mut rec = base();
    rec.responsibility.main_entry = Some(corporate("Main Corp"));
    rec.responsibility.added_entries = vec![person("A", Some(ResponsibilityLevel::Alternative)), person("B", Some(ResponsibilityLevel::Secondary)), corporate("C")];
    let data = write(&rec, marc21);
    let t = tags(&data);
    assert_eq!((count(&t, "100"), count(&t, "110")), (0, 1), "{:?}", t);
    assert_eq!((count(&t, "700"), count(&t, "710")), (2, 1), "{:?}", t);

    let out = read(data);
    assert!(matches!(out.responsibility.main_entry, Some(Agent::CorporateBody(ref c)) if c.name == "Main Corp"));
    let kinds: Vec<_> = out.responsibility.added_entries.iter().map(|a| (a.kind(), a.name().to_string())).collect();
    assert_eq!(kinds, vec![("person", "A".into()), ("person", "B".into()), ("corporate_body", "C".into())]);
}

#[test]
fn added_entry_without_name_is_its_own_agent() {
    let unimarc = MarcFormat::Unimarc(Encoding::Utf8);
    let mut rec = base();
    rec.responsibility.added_entries = vec![
        person("Dupont", Some(ResponsibilityLevel::Alternative)),
        Agent::Person(Person {
            forename: Some("Jean".into()),
            responsibility_level: Some(ResponsibilityLevel::Alternative),
            ..Default::default()
        }),
    ];
    let out = read(write(&rec, unimarc));
    assert_eq!(out.responsibility.added_entries.len(), 2, "{:?}", out.responsibility.added_entries);
    match &out.responsibility.added_entries[0] {
        Agent::Person(p) => assert_eq!((p.name.as_str(), p.forename.as_deref()), ("Dupont", None)),
        other => panic!("{:?}", other),
    }
    match &out.responsibility.added_entries[1] {
        Agent::Person(p) => assert_eq!((p.name.as_str(), p.forename.as_deref()), ("", Some("Jean"))),
        other => panic!("{:?}", other),
    }
}
