use marc_rs_derive::MarcPaths;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

mod types;
pub use types::*;

use crate::Encoding;

// ── Path resolution types ───────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    VecPush,
    VecStructCreator,
    VecStructField,
    OptionInit,
    OptionSet,
}

pub trait MarcPaths: Sized {
    const IS_LEAF: bool;
    fn from_marc_str(s: &str) -> Self;
    fn to_marc_str(&self) -> String;
    fn marc_set(&mut self, path: &str, value: &str) -> bool;
    fn marc_get_option(&self, path: &str) -> Option<String>;
    fn marc_get_vec(&self, path: &str) -> Option<Vec<String>>;
    fn marc_path_kind(path: &str) -> Option<PathKind>;
    fn marc_has_path(path: &str) -> bool;
    fn marc_is_vec_leaf(path: &str) -> bool;
    fn marc_creator_field() -> &'static str;
    /// Dotted path of the first `Vec<Struct>` that `path` goes through
    /// (e.g. `"local.items.barcode"` → `"local.items"`).
    fn marc_vec_container(path: &str) -> Option<String>;
    /// Appends a default element to the `Vec<Struct>` at `container`.
    fn marc_push_new(&mut self, container: &str) -> bool;
    /// Like [`MarcPaths::marc_set`], but a value under a `Vec<Struct>` always goes to
    /// its last element: the creator field does not start a new one.
    fn marc_set_in_last(&mut self, path: &str, value: &str) -> bool;
    /// Values of `path` for each element of the `Vec<Struct>` it goes through,
    /// one entry per element (empty when the element has no value).
    fn marc_get_vec_aligned(&self, path: &str) -> Option<Vec<Vec<String>>>;
}

// ── FromRuleValue: serde bridge for enum ↔ string conversion ────────────────

pub trait FromRuleValue: Sized + DeserializeOwned + Serialize {
    fn from_rule_value(s: &str) -> Self;
    fn to_rule_value(&self) -> String;
}

macro_rules! impl_from_rule_value {
    ($type:ty, $other:path) => {
        impl FromRuleValue for $type {
            fn from_rule_value(s: &str) -> Self {
                serde_json::from_value(serde_json::Value::String(s.to_string())).unwrap_or_else(|_| $other(s.to_string()))
            }
            fn to_rule_value(&self) -> String {
                match serde_json::to_value(self).ok() {
                    Some(serde_json::Value::String(s)) => s,
                    _ => match self {
                        $other(s) => s.clone(),
                        _ => unreachable!(),
                    },
                }
            }
        }
    };
}

impl_from_rule_value!(Language, Language::Other);
impl_from_rule_value!(Country, Country::Other);
impl_from_rule_value!(TargetAudience, TargetAudience::Other);
impl_from_rule_value!(ClassificationScheme, ClassificationScheme::Other);
impl_from_rule_value!(SubjectType, SubjectType::Other);
impl_from_rule_value!(NoteType, NoteType::Other);
impl_from_rule_value!(LinkType, LinkType::Other);
impl_from_rule_value!(Relator, Relator::Other);
impl_from_rule_value!(ResponsibilityLevel, ResponsibilityLevel::Other);

macro_rules! impl_from_rule_value_char {
    ($type:ty, $other:path) => {
        impl FromRuleValue for $type {
            fn from_rule_value(s: &str) -> Self {
                serde_json::from_value(serde_json::Value::String(s.to_string())).unwrap_or_else(|_| $other(s.chars().next().unwrap_or(' ')))
            }
            fn to_rule_value(&self) -> String {
                match serde_json::to_value(self).ok() {
                    Some(serde_json::Value::String(s)) => s,
                    _ => match self {
                        $other(c) => c.to_string(),
                        _ => unreachable!(),
                    },
                }
            }
        }
    };
}

impl_from_rule_value_char!(RecordStatus, RecordStatus::Other);
impl_from_rule_value_char!(RecordType, RecordType::Other);
impl_from_rule_value_char!(BibliographicLevel, BibliographicLevel::Other);

/// One catalog validation failure when mapping raw MARC → [`Record`]:
/// either a value that failed its `pattern`, or a missing mandatory field
/// (then `pattern` and `value` are empty).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordValidationIssue {
    pub tag: String,
    pub subfield: Option<char>,
    pub target_path: String,
    pub value: String,
    pub pattern: String,
}

fn default_record_valid() -> bool {
    true
}

// ── MarcPaths leaf implementations for value enums ──────────────────────────

macro_rules! impl_marc_leaf {
    ($ty:ty) => {
        impl MarcPaths for $ty {
            const IS_LEAF: bool = true;
            fn from_marc_str(s: &str) -> Self {
                <$ty as FromRuleValue>::from_rule_value(s)
            }
            fn to_marc_str(&self) -> String {
                <$ty as FromRuleValue>::to_rule_value(self)
            }
            fn marc_set(&mut self, _: &str, _: &str) -> bool {
                false
            }
            fn marc_get_option(&self, _: &str) -> Option<String> {
                None
            }
            fn marc_get_vec(&self, _: &str) -> Option<Vec<String>> {
                None
            }
            fn marc_path_kind(_: &str) -> Option<PathKind> {
                None
            }
            fn marc_has_path(_: &str) -> bool {
                false
            }
            fn marc_is_vec_leaf(_: &str) -> bool {
                false
            }
            fn marc_creator_field() -> &'static str {
                ""
            }
            fn marc_vec_container(_: &str) -> Option<String> {
                None
            }
            fn marc_push_new(&mut self, _: &str) -> bool {
                false
            }
            fn marc_set_in_last(&mut self, _: &str, _: &str) -> bool {
                false
            }
            fn marc_get_vec_aligned(&self, _: &str) -> Option<Vec<Vec<String>>> {
                None
            }
        }
    };
}

impl_marc_leaf!(Language);
impl_marc_leaf!(Country);
impl_marc_leaf!(TargetAudience);
impl_marc_leaf!(ClassificationScheme);
impl_marc_leaf!(SubjectType);
impl_marc_leaf!(NoteType);
impl_marc_leaf!(LinkType);
impl_marc_leaf!(Relator);
impl_marc_leaf!(ResponsibilityLevel);

// ── Agent: an enum, so MarcPaths is written by hand ─────────────────────────
//
// Paths go to the current variant. The pseudo-field `kind` (`"person"`,
// `"corporate_body"`, `"meeting"`) reads the variant, and setting it replaces
// the agent with an empty one of that variant: the dictionary's field `type`
// is applied that way when an occurrence starts a new agent.

impl Default for Agent {
    fn default() -> Self {
        Agent::Person(Person::default())
    }
}

impl Agent {
    pub fn kind(&self) -> &'static str {
        match self {
            Agent::Person(_) => "person",
            Agent::CorporateBody(_) => "corporate_body",
            Agent::Meeting(_) => "meeting",
        }
    }

    pub fn from_kind(kind: &str) -> Option<Self> {
        match kind {
            "person" => Some(Agent::Person(Person::default())),
            "corporate_body" => Some(Agent::CorporateBody(CorporateBody::default())),
            "meeting" => Some(Agent::Meeting(Meeting::default())),
            _ => None,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Agent::Person(p) => &p.name,
            Agent::CorporateBody(c) => &c.name,
            Agent::Meeting(m) => &m.name,
        }
    }
}

macro_rules! agent_dispatch {
    ($self:expr, $a:ident => $e:expr) => {
        match $self {
            Agent::Person($a) => $e,
            Agent::CorporateBody($a) => $e,
            Agent::Meeting($a) => $e,
        }
    };
}

const AGENT_KIND: &str = "kind";

impl MarcPaths for Agent {
    const IS_LEAF: bool = false;
    fn from_marc_str(_: &str) -> Self {
        unreachable!("container")
    }
    fn to_marc_str(&self) -> String {
        unreachable!("container")
    }
    fn marc_set(&mut self, path: &str, value: &str) -> bool {
        if path == AGENT_KIND {
            return match Agent::from_kind(value) {
                Some(agent) => {
                    *self = agent;
                    true
                }
                None => false,
            };
        }
        agent_dispatch!(self, a => a.marc_set(path, value))
    }
    fn marc_get_option(&self, path: &str) -> Option<String> {
        if path == AGENT_KIND {
            return Some(self.kind().to_string());
        }
        agent_dispatch!(self, a => a.marc_get_option(path))
    }
    fn marc_get_vec(&self, path: &str) -> Option<Vec<String>> {
        agent_dispatch!(self, a => a.marc_get_vec(path))
    }
    fn marc_path_kind(path: &str) -> Option<PathKind> {
        if path == AGENT_KIND {
            return Some(PathKind::OptionSet);
        }
        Person::marc_path_kind(path).or_else(|| CorporateBody::marc_path_kind(path)).or_else(|| Meeting::marc_path_kind(path))
    }
    fn marc_has_path(path: &str) -> bool {
        path == AGENT_KIND || Person::marc_has_path(path) || CorporateBody::marc_has_path(path) || Meeting::marc_has_path(path)
    }
    fn marc_is_vec_leaf(path: &str) -> bool {
        Person::marc_is_vec_leaf(path) || CorporateBody::marc_is_vec_leaf(path) || Meeting::marc_is_vec_leaf(path)
    }
    fn marc_creator_field() -> &'static str {
        "name"
    }
    fn marc_vec_container(path: &str) -> Option<String> {
        Person::marc_vec_container(path)
            .or_else(|| CorporateBody::marc_vec_container(path))
            .or_else(|| Meeting::marc_vec_container(path))
    }
    fn marc_push_new(&mut self, container: &str) -> bool {
        agent_dispatch!(self, a => a.marc_push_new(container))
    }
    fn marc_set_in_last(&mut self, path: &str, value: &str) -> bool {
        if path == AGENT_KIND {
            return self.marc_set(path, value);
        }
        agent_dispatch!(self, a => a.marc_set_in_last(path, value))
    }
    fn marc_get_vec_aligned(&self, path: &str) -> Option<Vec<Vec<String>>> {
        agent_dispatch!(self, a => a.marc_get_vec_aligned(path))
    }
}

/// High-level semantic representation of a MARC bibliographic record,
/// organized following the standard block numbering (0XX-9XX).
#[derive(Debug, Clone, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    #[marc(skip)]
    pub leader: Leader,
    #[marc(skip)]
    #[serde(skip)]
    pub encoding: Option<Encoding>,
    /// False when a mandatory field is missing or a bound value failed a
    /// catalog `pattern` check (see `validation_issues`).
    #[marc(skip)]
    #[serde(default = "default_record_valid")]
    pub valid: bool,
    /// Details for each pattern mismatch (non-fatal: record is still returned).
    #[marc(skip)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub validation_issues: Vec<RecordValidationIssue>,
    /// Indicators and fields the dictionary does not map, for a faithful
    /// write back to the source format.
    #[marc(skip)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_extras: Option<RawExtras>,
    /// 0XX - Identification
    #[serde(default)]
    pub identification: Identification,
    /// 1XX - Coded information
    #[serde(default)]
    pub coded: Coded,
    /// 2XX - Descriptive information
    #[serde(default)]
    pub description: Description,
    /// 3XX - Notes
    #[serde(default)]
    pub notes: Notes,
    /// 4XX - Links to other bibliographic records
    #[serde(default)]
    pub links: Links,
    /// 5XX - Associated titles
    #[serde(default)]
    pub associated_titles: AssociatedTitles,
    /// 6XX - Subject indexing
    #[serde(default)]
    pub indexing: Indexing,
    /// 7XX - Responsibility
    #[serde(default)]
    pub responsibility: Responsibility,
    /// 8XX - International data
    #[serde(default)]
    pub international: International,
    /// 9XX - National and local data
    #[serde(default)]
    pub local: Local,
}

impl Default for Record {
    fn default() -> Self {
        Self {
            leader: Leader::default(),
            encoding: None,
            valid: true,
            validation_issues: Vec::new(),
            raw_extras: None,
            identification: Identification::default(),
            coded: Coded::default(),
            description: Description::default(),
            notes: Notes::default(),
            links: Links::default(),
            associated_titles: AssociatedTitles::default(),
            indexing: Indexing::default(),
            responsibility: Responsibility::default(),
            international: International::default(),
            local: Local::default(),
        }
    }
}

impl Record {
    /// Multi-line report of [`Self::validation_issues`] for logging or CLI output.
    pub fn validation_report(&self) -> String {
        if self.validation_issues.is_empty() {
            return String::new();
        }
        let mut s = String::from("catalog validation failed:\n");
        for issue in &self.validation_issues {
            if issue.pattern.is_empty() {
                s.push_str(&format!("  tag {} is mandatory but missing\n", issue.tag));
                continue;
            }
            let sub = issue.subfield.map(|c| format!("${}", c)).unwrap_or_else(|| "-".to_string());
            s.push_str(&format!(
                "  tag {} subfield {} path {} value {:?} pattern {}\n",
                issue.tag, sub, issue.target_path, issue.value, issue.pattern
            ));
        }
        s
    }

    pub fn authors(&self) -> impl Iterator<Item = &Agent> {
        self.responsibility.main_entry.iter().chain(self.responsibility.added_entries.iter())
    }

    pub fn languages(&self) -> &[Language] {
        &self.coded.languages
    }

    pub fn titles(&self) -> Vec<&Title> {
        let mut out = Vec::new();
        if let Some(t) = &self.description.title {
            out.push(t);
        }
        if let Some(t) = &self.associated_titles.uniform_title {
            out.push(t);
        }
        out
    }

    pub fn audience(&self) -> Option<&TargetAudience> {
        self.coded.target_audience.as_ref()
    }

    pub fn isbn(&self) -> &[Isbn] {
        &self.identification.isbn
    }

    pub fn items(&self) -> &[Item] {
        &self.local.items
    }

    pub fn media_type(&self) -> &RecordType {
        &self.leader.record_type
    }

    /// Join all ISBN values with ", ". Returns None if there are no ISBNs.
    pub fn isbn_string(&self) -> Option<String> {
        if self.identification.isbn.is_empty() {
            return None;
        }
        Some(self.identification.isbn.iter().map(|i| i.value.as_str()).collect::<Vec<_>>().join(", "))
    }

    /// Main title string (`description.title.main`).
    pub fn title_main(&self) -> Option<&str> {
        self.description.title.as_ref().map(|t| t.main.as_str())
    }

    /// Value of the first subject entry.
    pub fn subject_main(&self) -> Option<&str> {
        self.indexing.subjects.first().map(|s| s.value.as_str())
    }

    /// All uncontrolled index terms.
    pub fn keywords(&self) -> &[String] {
        &self.indexing.uncontrolled_terms
    }

    /// Date of the first publication entry.
    pub fn publication_date(&self) -> Option<&str> {
        self.description.publication.first().and_then(|p| p.date.as_deref())
    }

    /// Extent field of the physical description.
    pub fn page_extent(&self) -> Option<&str> {
        self.description.physical_description.as_ref().and_then(|p| p.extent.as_deref())
    }

    /// Dimensions field of the physical description.
    pub fn dimensions(&self) -> Option<&str> {
        self.description.physical_description.as_ref().and_then(|p| p.dimensions.as_deref())
    }

    /// Accompanying material field of the physical description.
    pub fn accompanying_material_text(&self) -> Option<&str> {
        self.description.physical_description.as_ref().and_then(|p| p.accompanying_material.as_deref())
    }

    /// Text of the first note of type `Contents`.
    pub fn table_of_contents_text(&self) -> Option<&str> {
        self.notes.items.iter().find_map(|n| matches!(n.note_type, Some(NoteType::Contents)).then(|| n.text.as_str()))
    }

    /// Text of the first note of type `Summary`.
    pub fn abstract_text(&self) -> Option<&str> {
        self.notes.items.iter().find_map(|n| matches!(n.note_type, Some(NoteType::Summary)).then(|| n.text.as_str()))
    }

    /// Text of the first note of type `General`.
    pub fn general_note_text(&self) -> Option<&str> {
        self.notes.items.iter().find_map(|n| matches!(n.note_type, Some(NoteType::General)).then(|| n.text.as_str()))
    }

    /// Primary language (first in `coded.languages`).
    pub fn lang_primary(&self) -> Option<&Language> {
        self.coded.languages.first()
    }

    /// Original language (first in `coded.original_languages`).
    pub fn lang_original(&self) -> Option<&Language> {
        self.coded.original_languages.first()
    }
}

/// 0XX - Identification block
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct Identification {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agency_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_version_date: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isbn: Vec<Isbn>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issn: Vec<Issn>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub national_bibliography_numbers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub national_library_record_numbers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legal_deposit_numbers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lccn: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub system_control_numbers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patent_numbers: Vec<PatentNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub technical_report_numbers: Vec<TechnicalReportNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub publisher_numbers: Vec<PublisherNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codens: Vec<Coden>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original_study_numbers: Vec<OriginalStudyNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub government_document_numbers: Vec<GovernmentDocumentNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub report_numbers: Vec<ReportNumber>,
}

/// 1XX - Coded information block
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct Coded {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<Language>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original_languages: Vec<Language>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<Country>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publication_dates: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_audience: Option<TargetAudience>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub geographic_area_codes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub time_period_codes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_entered_on_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_of_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date1: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub government_publication: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_record: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cataloging_language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transliteration_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character_set: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_character_set: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_of_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place_of_publication_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cataloging_source_code: Option<String>,
}

/// 2XX - Descriptive information block
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct Description {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<Title>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub publication: Vec<Publication>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physical_description: Option<PhysicalDescription>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<SeriesStatement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub varying_titles: Vec<VaryingTitle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frequency: Option<String>,
}

/// 3XX - Notes block
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct Notes {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Note>,
}

/// 4XX - Links to other bibliographic records
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct Links {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<LinkedRecord>,
}

/// 5XX - Associated titles block
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct AssociatedTitles {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uniform_title: Option<Title>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_title: Option<Title>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former_titles: Vec<Title>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variant_titles: Vec<Title>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abbreviated_title: Option<String>,
}

/// 6XX - Subject indexing block
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct Indexing {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<Subject>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classifications: Vec<Classification>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uncontrolled_terms: Vec<String>,
}

/// 7XX - Responsibility block
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct Responsibility {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_entry: Option<Agent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_entries: Vec<Agent>,
}

/// 8XX - International data block
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct International {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cataloging_sources: Vec<CatalogingSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub location_call_numbers: Vec<LocationCallNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub electronic_locations: Vec<ElectronicLocation>,
    /// MARC21 850 - Holding institution
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holding_institutions: Vec<String>,
}

/// 9XX - National and local data block
#[derive(Debug, Clone, Default, Serialize, Deserialize, MarcPaths)]
#[serde(rename_all = "camelCase")]
pub struct Local {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}
