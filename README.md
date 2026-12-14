[![crates.io](https://img.shields.io/crates/v/marc-rs.svg)](https://crates.io/crates/marc-rs)
[![docs.rs](https://docs.rs/marc-rs/badge.svg)](https://docs.rs/marc-rs)

# marc-rs

Rust library for reading and writing bibliographic records in **MARC21**, **UNIMARC**, and **MARC XML** formats.

## What the library does

```
.mrc / .xml file
      │
      ▼
 RawRecord          ← zero-copy view over raw ISO2709 bytes
      │  JSON dictionary (marc21.json / unimarc.json)
      ▼
   Record           ← structured semantic model, serializable to JSON
```

The format (MARC21 or UNIMARC) and the character encoding are **auto-detected** on read.
The reverse conversion (`Record → binary`) is also supported.

## Features

- Read and write binary MARC21, binary UNIMARC, MARC XML
- Auto-detection of format and encoding
- High-level `Record` model organized by blocks (0XX–9XX)
- Helpers on `Record`: `title_main()`, `authors()`, `isbn()`, `media_type()`, etc.
- Serde support: native JSON serialization/deserialization
- Encodings: UTF-8, MARC-8, ISO-5426, ISO-8859-*

## Installation

```toml
[dependencies]
marc-rs = "2.0"
```

## Usage

### Read records from a file

```rust
use marc_rs::MarcReader;

let reader = MarcReader::from_file("records.mrc".as_ref())?;
let records = reader.into_records()?;

for record in &records {
    println!("{:?}", record.title_main());
    println!("{:?}", record.media_type());   // RecordType: LanguageMaterial, Video, Sound…
    println!("{:?}", record.authors().collect::<Vec<_>>());
}
```

### Read from bytes

```rust
use marc_rs::{parse_records, MarcReader, Encoding};

// Auto-detect format + encoding
let records = parse_records(&data)?;

// Force encoding if the record is incorrectly declared
let records = MarcReader::from_bytes(data)?
    .with_encoding(Encoding::Iso5426)
    .into_records()?;
```

### Convert a Record to binary MARC21

```rust
use marc_rs::{MarcFormat, Encoding};

let format = MarcFormat::Marc21(Encoding::Utf8);
let raw = format.to_raw(&record)?;
std::fs::write("out.mrc", raw.data())?;
```

### JSON serialization

```rust
let json = serde_json::to_string_pretty(&record)?;
let record: marc_rs::Record = serde_json::from_str(&json)?;
```

## How dictionaries work

The translation between raw MARC fields and the `Record` model is driven by two JSON files:
`resources/marc21.json` and `resources/unimarc.json`. These files are compiled into the binary via `include_str!`.

### Dictionary structure

```json
{
  "$schema": "dictionary.schema.json",
  "name": "marc21",
  "leader": [ ... ],
  "encoding_indicator": { ... },
  "rules": { ... },
  "blocks": [ ... ]
}
```

#### `leader`

List of positions within the 24 bytes of the ISO2709 leader. Each entry extracts one or more bytes and translates them to a field of the model.

```json
{ "position": 6, "target": "record_type", "rules": [
    { "raw": "a", "value": "languageMaterial" },
    { "raw": "g", "value": "projectedMedium" }
]}
```

→ Byte 6 of the leader becomes `record.leader.record_type`.

#### `encoding_indicator`

Indicates where to read the character encoding:
- **MARC21**: byte 9 of the leader (`"a"` = UTF-8, ` ` = MARC-8)
- **UNIMARC**: subfield `$a` of field 100, positions 26–29 (`"50  "` = UTF-8, `"0103"` = ISO 646 + ISO 5426)

#### `rules`

Named reusable translation tables. Example: the `"languages"` table is shared by all language fields to translate `"fre"` → `"french"`, `"eng"` → `"english"`, etc.

A raw code appears once per table. When several raw codes give the same value, exactly one of them is marked `"canonical"`: it is the one written back.

```json
{ "raw": "fre", "value": "french", "canonical": true },
{ "raw": "fra", "value": "french" }
```

Country codes come in two tables: `countries_iso3166` (UNIMARC 102, `AT` = Austria) and `countries_marc` (MARC21 008/15-17, `au` = Austria). A code missing from a table is kept as is (`Country::Other("nyu")`).

#### `blocks`

List of field blocks (0XX, 1XX, 2XX…). Each block contains **fields** (`FieldDef`) with their **subfields** (`SubfieldBinding`).

A subfield binding maps a MARC subfield code to a dotted path in the `Record` model:

```json
{
  "tag": "245",
  "subfields": [
    { "code": "a", "target": "description.title.main" },
    { "code": "b", "target": "description.title.subtitle" },
    { "code": "c", "target": "description.title.responsibility" }
  ]
}
```

For fields with fixed-length subfields (such as UNIMARC 100$a), a `"slice"` allows extracting a specific position:

```json
{ "code": "a", "target": "coded.date_entered_on_file", "slice": { "offset": 0, "length": 8 } }
```

#### Repeated fields, defaults and agents

Each occurrence of a tag whose subfields go into a `Vec<Struct>` (items, ISBNs, subjects…) makes **one element**, whichever subfields it carries. On write, each element gives one occurrence, every subfield read from that element.

- `"defaults"`: values every element made by the field carries, e.g. `{ "heading_type": "topical" }` on 606. On write, an element goes to the field only if it carries them.
- `"type"`: for agents (`responsibility.main_entry.*`, `responsibility.added_entries.*`), the kind of agent the field makes: `person`, `corporate_body` or `meeting`.
- `"fallback": true`: on write, the field also takes the elements no other field of the same structure takes (UNIMARC 701 takes the persons without a responsibility level, 686 the classifications that 675/676/680 do not take). At most one per structure and agent kind.

```json
{ "tag": "702", "type": "person", "defaults": { "responsibility_level": "secondary" }, "subfields": [ ... ] }
```

#### Fields read but not written

`"reverse": false` reads a field without writing it back. Its targets must be written by another field, or the loss is declared with `"lossy": true`, explained in `"note"` (JSON has no comments):

```json
{ "tag": "008", "type": "control", "slice": { "offset": 0, "length": 6 }, "target": "coded.date_entered_on_file",
  "reverse": false, "lossy": true, "note": "YYMMDD here, YYYYMMDD in UNIMARC 100" }
```

#### Checks at load time

A dictionary is rejected when it has an unknown key (e.g. `"subfeilds"`), a malformed tag or subfield code, a slice outside its field or the 24-byte leader, two written slices on the same bytes, a binding listed twice, an ambiguous translation table, a second `fallback` for one structure, or a field read but not written that is not declared `lossy`.

`resources/dictionary.schema.json` is the JSON Schema of the files, generated from the Rust structs; editors use it through `"$schema"`. Regenerate it after changing `src/format/config.rs`:

```sh
MARC_RS_UPDATE_SCHEMA=1 cargo test schema
```

### Format auto-detection

On read, the engine checks whether the record contains field `200` (UNIMARC title) without field `245` (MARC21 title). If so → UNIMARC; otherwise → MARC21.

### Adding new fields

To map a field not yet supported, simply add an entry in the appropriate block of the JSON file — no Rust code to modify.

## `Record` model

```
Record
├── leader          (RecordType, BibliographicLevel, RecordStatus…)
├── identification  (ISBN, ISSN, LCCN, control numbers…)
├── coded           (languages, country, target audience, dates…)
├── description     (title, edition, publication, physical description…)
├── notes           (general notes, summary, table of contents…)
├── links           (links to other records)
├── associated_titles
├── indexing        (subjects, classifications, uncontrolled terms)
├── responsibility  (main and added entries)
├── international   (cataloging sources, locations, electronic access, holding institutions)
└── local           (items / holdings)
```

Available helpers on `Record`:

| Method | Return |
|--------|--------|
| `media_type()` | `&RecordType` (text, video, sound…) |
| `authors()` | `Iterator<Item = &Agent>` |
| `titles()` | `Vec<&Title>` |
| `title_main()` | `Option<&str>` |
| `isbn()` | `&[Isbn]` |
| `isbn_string()` | `Option<String>` |
| `languages()` | `&[Language]` |
| `lang_primary()` | `Option<&Language>` |
| `lang_original()` | `Option<&Language>` |
| `audience()` | `Option<&TargetAudience>` |
| `subject_main()` | `Option<&str>` |
| `keywords()` | `&[String]` |
| `publication_date()` | `Option<&str>` |
| `abstract_text()` | `Option<&str>` |
| `general_note_text()` | `Option<&str>` |
| `table_of_contents_text()` | `Option<&str>` |
| `page_extent()` | `Option<&str>` |
| `dimensions()` | `Option<&str>` |
| `accompanying_material_text()` | `Option<&str>` |
| `items()` | `&[Item]` |

## Record validation

The dictionary can flag two kinds of problems while mapping raw MARC → `Record`:

- **Missing mandatory field**: fields marked `"mandatory": true` (e.g. MARC21 `001`, `008`, `245`).
- **Pattern mismatch**: fields with a `"pattern"` regex that the value does not match.

When either occurs, `record.valid` is set to `false` and one entry is added to
`record.validation_issues` (`pattern` is empty for a missing mandatory field):

```rust
let record: marc_rs::Record = /* … */;
if !record.valid {
    eprintln!("{}", record.validation_report());
}
```

The CLI prints the report to stderr when a record is invalid.

## Total specification coverage

The dictionaries explicitly map the fields that have a typed home in `Record`.
Everything else in the MARC21 / UNIMARC specification is still **kept and written
back**, so no data is lost even for fields the model does not describe:

- a field whose tag the dictionary does not describe — or lists without any
  binding (the `spec_coverage` block of each dictionary) — is stored verbatim in
  `record.raw_extras.fields`;
- a **subfield** of a mapped field that no binding consumes is kept per
  occurrence in `record.raw_extras.unmapped_subfields`;
- read indicators that differ from the dictionary are kept so they are written
  back unchanged.

Indicators and unmapped subfields are put back only when the tag is written as
many times as it was read: if elements were added or removed, the dictionary's
indicators apply and nothing moves to another occurrence.

Some content is still not kept:

- a value rejected by its `pattern` (reported in `validation_issues`);
- the extra occurrences of a repeated subfield bound to a single value (the last one wins);
- positions of a fixed-length subfield or control field that no slice maps;
- the original order of subfields within a field (unmapped ones are written after the mapped ones).

`raw_extras` records the dictionary it was read with (`format`) and is only
written back to that same format, so reading MARC21 and writing UNIMARC does not
leak MARC21-only data.

The JSON dictionaries are therefore a **projection dictionary**: they describe
how to fill the typed model, not an exhaustive mirror of the standard. Listing a
field (even with no subfields) makes it part of the dictionary; mapping its
subfields to typed paths is optional and can be done incrementally.

## Derive macro: `#[derive(MarcPaths)]`

The `marc-rs-derive` crate provides a procedural macro that generates the `MarcPaths` trait for every struct in the `Record` model. This trait is the bridge between the dictionary engine and the Rust structs: given a dotted path string like `"description.title.main"`, it can read or write the corresponding field at runtime without any reflection.

### What the macro generates

For each field of a struct (unless annotated with `#[marc(skip)]`), the macro inspects the type and classifies it:

| Field type | Classification | Generated behaviour |
|------------|---------------|---------------------|
| `String` | scalar | set directly |
| `Option<String>` | optional scalar | wrap in `Some` on write |
| `Vec<String>` | vec of scalars | push on write |
| `Option<T>` where T: MarcPaths | optional sub-struct | lazy-init with `get_or_insert_with(T::default)` |
| `Vec<T>` where T: MarcPaths | vec of sub-structs | `marc_set`: append a new item when the *creator field* is set, otherwise mutate the last item |
| `T` (bare) | embedded sub-struct | delegate directly |

The **creator field** of a struct is its first `String` or `Option<String>` field. When `marc_set` gets the creator path of a `Vec<T>` entry, it pushes a new `T::default()` and sets that field on it; other paths update the last element. This is convenient to build a record by hand.

The dictionary engine does not rely on it: it starts one element per occurrence of a tag with `marc_push_new`, then writes every subfield into it with `marc_set_in_last`, and reads elements back with `marc_get_vec_aligned` (one entry per element, so a missing value never shifts the others).

### Generated trait methods

| Method | Purpose |
|--------|---------|
| `marc_set(path, value)` | Write a value at a dotted path |
| `marc_get_option(path)` | Read an `Option<String>` from a dotted path |
| `marc_get_vec(path)` | Read a `Vec<String>` from a dotted path |
| `marc_path_kind(path)` | Classify the path (scalar / vec-push / vec-struct / option-init) — used by the engine to decide how to apply a subfield binding |
| `marc_has_path(path)` | Check whether a path is valid for this struct |
| `marc_is_vec_leaf(path)` | Check whether a path points to a `Vec` of scalars |
| `marc_creator_field()` | Return the name of the creator field |
| `marc_vec_container(path)` | Path of the first `Vec<T>` the path goes through (`"local.items.barcode"` → `"local.items"`) |
| `marc_push_new(container)` | Append a default element to that `Vec<T>` |
| `marc_set_in_last(path, value)` | Like `marc_set`, but always write into the last element |
| `marc_get_vec_aligned(path)` | Values of the path for each element of the `Vec<T>`, one entry per element |

`Agent` is an enum, so it implements `MarcPaths` by hand: paths go to the current variant, and the pseudo-field `kind` (`person`, `corporate_body`, `meeting`) reads the variant or, when set, replaces the agent with an empty one of that kind.

### `#[marc(skip)]`

Fields annotated with `#[marc(skip)]` are excluded from path routing. In `Record` this is used for `leader` (populated separately from the ISO2709 header bytes) and `encoding` (an internal hint, not mapped from the dictionary).

### Example

```rust
#[derive(MarcPaths)]
pub struct Description {
    pub title: Option<Title>,       // path "title" → lazy-init Option<Title>
    pub edition: Option<String>,    // path "edition" → Option<String>
    pub publication: Vec<Publication>, // path "publication.date" → last or new Publication
}
```

A dictionary rule `{ "target": "description.title.main" }` causes the engine to call:

```
record.marc_set("description.title.main", "Guerre et Paix")
```

which recursively traverses `description` → `title` (lazy-init) → sets the `main` field on `Title`.

---

## Command-line tool

The crate ships an optional standalone binary `marc-rs` for inspecting and converting MARC files from the terminal. Input format (binary ISO2709 or MARC-XML) is auto-detected.

### Installation

```bash
cargo install marc-rs
```

### Usage

```bash
# Display fields in human-readable form (default)
marc-rs records.mrc

# JSON array of all records
marc-rs records.mrc json

# MARC-XML output
marc-rs records.mrc xml

# Convert to MARC21 UTF-8 binary
marc-rs records.mrc marc21-utf8 > out.mrc

# Convert to MARC21 MARC-8 binary
marc-rs records.mrc marc21-marc8 > out.mrc

# Convert to UNIMARC ISO-5426 binary
marc-rs records.mrc unimarc-iso5426 > out.mrc

# Convert to UNIMARC UTF-8 binary
marc-rs records.mrc unimarc-utf8 > out.mrc

# Force input encoding (overrides what is declared in the record)
marc-rs --encoding iso5426 records.mrc fields
```

Output format argument summary:

| Format argument | Output |
|----------------|--------|
| `fields` (default) | Human-readable field/subfield listing |
| `json` | JSON array of `Record` objects |
| `xml` | MARC-XML collection |
| `marc21-utf8` | Binary ISO2709, MARC21, UTF-8 |
| `marc21-marc8` | Binary ISO2709, MARC21, MARC-8 |
| `unimarc-utf8` | Binary ISO2709, UNIMARC, UTF-8 |
| `unimarc-iso5426` | Binary ISO2709, UNIMARC, ISO-5426 |
| `unimarc-iso8859-2/3/5` | Binary ISO2709, UNIMARC, Latin/Cyrillic |

When using `cargo run` instead of an installed binary:

```bash
cargo run --bin marc-rs -- [--encoding <ENC>] <MARC-FILE> [FORMAT]
```

## Supported encodings

| Identifier | Description |
|------------|-------------|
| `utf8` | Unicode UTF-8 |
| `marc8` | MARC-8 (fallback to Windows-1252) |
| `iso5426` | ISO-5426 (extended bibliographic Latin) |
| `iso8859-2`, `iso8859-3`, `iso8859-5` | Latin-2, Latin-3, Cyrillic |

## References

- [MARC 21 Format for Bibliographic Data](https://www.loc.gov/marc/bibliographic/)
- [MARC XML Schema](https://www.loc.gov/standards/marcxml/schema/MARC21slim.xsd)
- [UNIMARC Manual](https://www.transition-bibliographique.fr/unimarc/manuel-unimarc-format-bibliographique/)

## License

MIT OR Apache-2.0
