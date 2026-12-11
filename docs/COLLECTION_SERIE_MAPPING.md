# Mapping MARC series data → Collection / Serie structs

This document explains how to build `Collection` and `Serie` structs (from your
other project) from the current `Record` model of marc-rs.

> **Note:** an earlier version of this document referred to `record.series()`,
> a `Series` enum and `record.collection_infos()` / `record.collection_links()`.
> Those APIs no longer exist. Series data now lives in
> `record.description.series` and `record.links.records` (see below).

---

## Your target structs (summary)

```rust
// Collection: éditorial series with optional hierarchy (primary / secondary / tertiary title)
pub struct Collection {
    pub id: Option<i32>,
    pub key: Option<String>,
    pub primary_title: Option<String>,
    pub secondary_title: Option<String>,
    pub tertiary_title: Option<String>,
    pub issn: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

// Serie: author-based or “suite” series (e.g. “James Bond”, numéros de tomes)
pub struct Serie {
    pub id: Option<i32>,
    pub key: Option<String>,
    pub name: Option<String>,
    pub issn: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}
```

- `id`, `created_at`, `updated_at`: **never from MARC** — set when persisting in your DB.
- `key`: **derived** — stable key for deduplication (e.g. normalized title, or ISSN when present).

---

## Source data in marc-rs

| Model path | MARC (UNIMARC / MARC21) | Contents |
|------------|-------------------------|----------|
| `record.description.series` | 225 / 490 | `Vec<SeriesStatement>`: `title` ($a), `volume` ($v), `issn` ($x) |
| `record.associated_titles.uniform_title` | 500 / 240 | `Option<Title>` (uniform title) |
| `record.associated_titles.key_title` | 530 / 222 | `Option<Title>` |
| `record.associated_titles.former_titles` | 520 / 247 | `Vec<Title>` |
| `record.associated_titles.variant_titles` | 517 / 540 / 246 | `Vec<Title>` |
| `record.associated_titles.abbreviated_title` | 531 | `Option<String>` |
| `record.links.records` | 410 / 411 / 421 … / 773 / 777 / 780 / 785 | `Vec<LinkedRecord>` (title, volume, issn, identifier, link_type) |
| `record.responsibility.added_entries` | 701 / 702 / 711 / 700 / 710 / 711 | `Vec<Agent>` (persons / corporate bodies / meetings) |

`Title` exposes `main`, `subtitle`, `responsibility`, … and `LinkedRecord`
exposes `identifier`, `title`, `volume`, `issn`, `link_type`, …

---

## How to build **Collection**

**When to create a Collection:**
entries that represent an editorial *collection* (often with an ISSN):
225/490 with `$x`, or a uniform title.

1. **primary_title**
   - Prefer `record.associated_titles.uniform_title` (uniform form) → `title.main`.
   - Else the first `record.description.series` entry with an `issn` → `series[i].title`.
   - Else the first `record.description.series` entry → `series[i].title`.

2. **secondary_title / tertiary_title**
   - `SeriesStatement` has no sub-series field in the current model; use
     `record.associated_titles` (uniform / variant) or the `links.records`
     titles to represent a hierarchy.

3. **issn**
   - `series[i].issn`, or the `issn` of the matching `links.records` entry.

4. **key**
   - Derive from `primary_title` (normalize: lowercase, no accents, replace spaces
     with `_`) or from `issn` when present (`issn:{issn}`) so the same collection
     always yields the same key.

5. **id, created_at, updated_at**
   - Leave `None` when creating from MARC; set when inserting/updating in DB.

**Example (pseudo-code):**

```rust
let mut collections = Vec::new();

if let Some(t) = &record.associated_titles.uniform_title {
    collections.push(Collection {
        id: None,
        key: make_key(&t.main, None),
        primary_title: Some(t.main.clone()),
        secondary_title: t.subtitle.clone(),
        tertiary_title: None,
        issn: None,
        created_at: None,
        updated_at: None,
    });
}

for s in &record.description.series {
    if s.issn.is_some() {
        collections.push(Collection {
            id: None,
            key: make_key(&s.title, s.issn.as_deref()),
            primary_title: Some(s.title.clone()),
            secondary_title: None,
            tertiary_title: None,
            issn: s.issn.clone(),
            created_at: None,
            updated_at: None,
        });
    }
}
```

---

## How to build **Serie**

**When to create a Serie:**
série/suite (often with volume numbers, “numéro de tome”): 225/490 when `$v`
is present and there is **no** ISSN, or a series added entry carried as an agent
(`record.responsibility.added_entries`).

1. **name**
   - A series statement treated as a série: `series[i].title` when
     `series[i].volume.is_some()` and `series[i].issn.is_none()`.
   - Or build a display name from `record.responsibility.added_entries`
     (e.g. person `name` + optional `dates`).

2. **issn**
   - Usually **None** for a série. Keep `series[i].issn` if the entry carries one.

3. **key**
   - Normalize `name` (e.g. slug) so the same série yields the same key.

4. **id, created_at, updated_at**
   - From DB, not MARC.

**Example (pseudo-code):**

```rust
let mut series = Vec::new();

for s in &record.description.series {
    if s.volume.is_some() && s.issn.is_none() {
        series.push(Serie {
            id: None,
            key: make_key(&s.title, None),
            name: Some(s.title.clone()),
            issn: s.issn.clone(),
            created_at: None,
            updated_at: None,
        });
    }
}
```

---

## Deduplication and links

- Use **key** (and optionally ISSN for collections) to deduplicate before
  inserting into your DB.
- `record.links.records` entries carry the parent `identifier` (e.g. 410 `$0`
  or 773 `$w`); use it to associate the notice with the right parent Collection
  or Serie in your DB (e.g. a `parent_id` or a link table).

---

## Summary table

| Field | Collection | Serie |
|-------|------------|-------|
| primary_title | uniform title / first series title | — |
| secondary_title / tertiary_title | associated titles / link titles | — |
| name | — | series title with `$v` and no ISSN, or agent display name |
| issn | `series[i].issn` / link `issn` | usually None |
| key | From primary_title or ISSN | From name |
| id, created_at, updated_at | From DB | From DB |
