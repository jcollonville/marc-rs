use std::collections::HashMap;

use regex::Regex;

use crate::encoding::Encoding;
use crate::error::MarcError;
use crate::format::build_iso2709;
use crate::format::config::*;
use crate::format::LeaderLayout;
use crate::format::ReverseFieldData;
use crate::raw::OwnedRawRecord;
use crate::raw::{RawField, RawRecord};
use crate::record::*;

// ---------------------------------------------------------------------------
// ConfigError
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum ConfigError {
    UnknownPath(String),
    UnknownRulesRef(String),
    InvalidDefaults(String),
    DuplicateTag(String),
    InvalidPattern(String, String),
    MixedContainers(String),
    /// A table lists the same raw code twice (table, raw).
    DuplicateRaw(String, String),
    /// Several raw codes give one value and none, or more than one, is `canonical`
    /// (table, value, raw codes).
    AmbiguousReverse(String, String, Vec<String>),
    /// A field definition breaks a layout rule (tag, reason).
    InvalidField(String, String),
    Json(serde_json::Error),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::UnknownPath(p) => write!(f, "unknown target path: {}", p),
            ConfigError::UnknownRulesRef(r) => write!(f, "unknown rules reference: {}", r),
            ConfigError::InvalidDefaults(d) => write!(f, "invalid defaults key: {}", d),
            ConfigError::DuplicateTag(t) => write!(f, "duplicate tag: {}", t),
            ConfigError::InvalidPattern(p, e) => write!(f, "invalid regex pattern {:?}: {}", p, e),
            ConfigError::MixedContainers(t) => write!(f, "field {} maps subfields into different repeated structures", t),
            ConfigError::DuplicateRaw(t, r) => write!(f, "table {}: raw code {:?} listed twice", t, r),
            ConfigError::AmbiguousReverse(t, v, raws) => write!(f, "table {}: value {:?} has raw codes {:?}: mark exactly one \"canonical\"", t, v, raws),
            ConfigError::InvalidField(t, reason) => write!(f, "field {}: {}", t, reason),
            ConfigError::Json(e) => write!(f, "JSON error: {}", e),
        }
    }
}

impl std::error::Error for ConfigError {}

// ---------------------------------------------------------------------------
// Path resolver: known paths -> typed getter/setter closures
// ---------------------------------------------------------------------------

type Setter = Box<dyn Fn(&mut Record, &str) + Send + Sync>;
type VecGetter = Box<dyn Fn(&Record) -> Vec<String> + Send + Sync>;
type OptionGetter = Box<dyn Fn(&Record) -> Option<String> + Send + Sync>;

struct ResolvedPath {
    kind: PathKind,
    setter: Setter,
    vec_getter: Option<VecGetter>,
    option_getter: Option<OptionGetter>,
}

fn resolve_path(path: &str) -> Result<ResolvedPath, ConfigError> {
    let kind = Record::marc_path_kind(path).ok_or_else(|| ConfigError::UnknownPath(path.to_string()))?;

    let ps = path.to_string();
    let pv = path.to_string();
    let po = path.to_string();

    let setter: Setter = Box::new(move |rec, v| {
        let _ = rec.marc_set(&ps, v);
    });

    let vec_getter: Option<VecGetter> = match kind {
        PathKind::VecPush | PathKind::VecStructCreator | PathKind::VecStructField => Some(Box::new(move |rec| rec.marc_get_vec(&pv).unwrap_or_default())),
        _ => None,
    };

    let option_getter: Option<OptionGetter> = match kind {
        PathKind::OptionSet | PathKind::OptionInit => Some(Box::new(move |rec| rec.marc_get_option(&po))),
        _ => None,
    };

    Ok(ResolvedPath {
        kind,
        setter,
        vec_getter,
        option_getter,
    })
}

// ---------------------------------------------------------------------------
// Compiled config: pre-resolved paths for runtime efficiency
// ---------------------------------------------------------------------------

struct CompiledBinding {
    code: u8,
    target_path: String,
    resolved: ResolvedPath,
    /// `Vec<Struct>` this binding writes into (e.g. `"local.items"`), if any.
    container: Option<String>,
    slice: Option<SliceDef>,
    trim_chars: Option<Vec<char>>,
    rules_entries: Option<Vec<TranslationRule>>,
    rules_default: Option<String>,
    pattern: Option<Regex>,
    pattern_source: Option<String>,
}

struct CompiledField {
    /// Original tag string from the catalog (e.g. `"995"`) for validation diagnostics.
    tag_label: String,
    tag: [u8; 3],
    indicators: [u8; 2],
    /// Values every element made by this field carries, as `(field, value)` under
    /// `base`: the agent `kind` from the dictionary's `type` first, then `defaults`.
    /// On write, an element goes to this field only if it carries them.
    defaults: Vec<(String, String)>,
    /// Path of the structure an occurrence fills: the `Vec<Struct>` container, or
    /// the parent of the bindings when the field has defaults (e.g. the main entry).
    base: Option<String>,
    /// On write, also takes the elements no other field with the same `base` takes.
    fallback: bool,
    reverse_enabled: bool,
    length: Option<usize>,
    mandatory: bool,
    control_target: Option<CompiledControlTarget>,
    bindings: Vec<CompiledBinding>,
    /// `Vec<Struct>` filled by this field: each occurrence of the tag makes one element.
    container: Option<String>,
}

struct CompiledControlTarget {
    target_path: String,
    resolved: ResolvedPath,
    slice: Option<SliceDef>,
    length: Option<usize>,
    rules_entries: Option<Vec<TranslationRule>>,
    rules_default: Option<String>,
    pattern: Option<Regex>,
    pattern_source: Option<String>,
}

struct CompiledLeaderPosition {
    position: usize,
    length: usize,
    target: String,
    rules_entries: Option<Vec<TranslationRule>>,
    rules_default: Option<String>,
    default_raw: Option<String>,
    pattern: Option<Regex>,
    pattern_source: Option<String>,
}

struct CompiledEncodingIndicator {
    leader_position: Option<usize>,
    tag: Option<[u8; 3]>,
    subfield: Option<u8>,
    slice: Option<SliceDef>,
    rules: Vec<EncodingRule>,
    default_raw: Option<String>,
}

pub struct CompiledConfig {
    /// Dictionary name (`"unimarc"`, `"marc21"`), recorded in [`RawExtras::format`].
    name: String,
    leader_positions: Vec<CompiledLeaderPosition>,
    directory_map: [u8; 4],
    encoding_indicator: Option<CompiledEncodingIndicator>,
    fields: Vec<CompiledField>,
}

// ---------------------------------------------------------------------------
// Rules resolution helpers
// ---------------------------------------------------------------------------

fn compile_optional_pattern(pat: &Option<String>) -> Result<(Option<Regex>, Option<String>), ConfigError> {
    match pat {
        None => Ok((None, None)),
        Some(s) if s.is_empty() => Ok((None, None)),
        Some(s) => Regex::new(s).map(|r| (Some(r), Some(s.clone()))).map_err(|e| ConfigError::InvalidPattern(s.clone(), e.to_string())),
    }
}

fn resolve_rules(rules_ref: &Option<RulesRef>, shared: &HashMap<String, SharedRulesTable>, binding_default: &Option<String>) -> Result<(Option<Vec<TranslationRule>>, Option<String>), ConfigError> {
    match rules_ref {
        None => Ok((None, None)),
        Some(RulesRef::Inline(entries)) => Ok((Some(entries.clone()), binding_default.clone())),
        Some(RulesRef::Ref(name)) => {
            let table = shared.get(name).ok_or_else(|| ConfigError::UnknownRulesRef(name.clone()))?;
            let default = binding_default.clone().or_else(|| table.default.clone());
            Ok((Some(table.entries.clone()), default))
        }
    }
}

fn forward_translate(raw: &str, entries: &Option<Vec<TranslationRule>>, default: &Option<String>) -> String {
    match entries {
        None => raw.to_string(),
        Some(entries) => {
            for rule in entries {
                if rule.raw.trim().eq_ignore_ascii_case(raw) {
                    return rule.value.clone();
                }
            }
            default.clone().unwrap_or_else(|| raw.to_string())
        }
    }
}

fn reverse_translate(value: &str, entries: &Option<Vec<TranslationRule>>) -> String {
    match entries {
        None => value.to_string(),
        Some(entries) => {
            let mut matching = entries.iter().filter(|rule| rule.value.eq_ignore_ascii_case(value));
            let first = matching.next();
            first
                .filter(|rule| rule.canonical)
                .or_else(|| matching.find(|rule| rule.canonical))
                .or(first)
                .map(|rule| rule.raw.clone())
                .unwrap_or_else(|| value.to_string())
        }
    }
}

/// A raw code appears once per table, and a value given by several raw codes
/// names exactly one of them `canonical`, the one written back.
/// Byte range `[start, end)` of a slice.
type Span = (usize, usize);
/// A byte range and the target it is written from.
type LabeledSpan = (Span, String);

fn check_table(label: &str, entries: &[TranslationRule]) -> Result<(), ConfigError> {
    let mut seen: HashMap<String, ()> = HashMap::new();
    let mut by_value: HashMap<String, Vec<&TranslationRule>> = HashMap::new();
    for rule in entries {
        let raw = rule.raw.trim().to_ascii_lowercase();
        if seen.insert(raw, ()).is_some() {
            return Err(ConfigError::DuplicateRaw(label.to_string(), rule.raw.clone()));
        }
        by_value.entry(rule.value.to_ascii_lowercase()).or_default().push(rule);
    }
    let mut values: Vec<_> = by_value.into_iter().collect();
    values.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, rules) in values {
        if rules.len() > 1 && rules.iter().filter(|r| r.canonical).count() != 1 {
            return Err(ConfigError::AmbiguousReverse(label.to_string(), rules[0].value.clone(), rules.iter().map(|r| r.raw.clone()).collect()));
        }
    }
    Ok(())
}

fn check_rules_ref(label: &str, rules: &Option<RulesRef>) -> Result<(), ConfigError> {
    match rules {
        Some(RulesRef::Inline(entries)) => check_table(label, entries),
        _ => Ok(()),
    }
}

fn parse_tag(s: &str) -> [u8; 3] {
    let bytes = s.as_bytes();
    let mut tag = [b' '; 3];
    let len = bytes.len().min(3);
    tag[..len].copy_from_slice(&bytes[..len]);
    tag
}

fn parse_indicators(ind: &Option<[String; 2]>) -> [u8; 2] {
    match ind {
        Some(arr) => {
            let i1 = arr[0].as_bytes().first().copied().unwrap_or(b' ');
            let i2 = arr[1].as_bytes().first().copied().unwrap_or(b' ');
            [i1, i2]
        }
        None => *b"  ",
    }
}

// ---------------------------------------------------------------------------
// Compile config
// ---------------------------------------------------------------------------

impl CatalogConfig {
    pub fn compile(&self) -> Result<CompiledConfig, ConfigError> {
        let mut fields = Vec::new();
        for block in &self.blocks {
            for field_def in &block.fields {
                let tag = parse_tag(&field_def.tag);
                let indicators = parse_indicators(&field_def.indicators);
                let reverse_enabled = field_def.reverse.unwrap_or(true);
                let is_control = field_def.field_type.as_deref() == Some("control");

                let control_target = if is_control {
                    if let Some(target) = &field_def.target {
                        let resolved = resolve_path(target)?;
                        let (rules_entries, rules_default) = resolve_rules(&field_def.rules, &self.rules, &None)?;
                        let (pattern, pattern_source) = compile_optional_pattern(&field_def.pattern)?;
                        Some(CompiledControlTarget {
                            target_path: target.clone(),
                            resolved,
                            slice: field_def.slice.clone(),
                            length: field_def.length,
                            rules_entries,
                            rules_default,
                            pattern,
                            pattern_source,
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };

                let mut bindings = Vec::new();
                if let Some(subs) = &field_def.subfields {
                    for sub in subs {
                        let resolved = resolve_path(&sub.target)?;
                        let (rules_entries, rules_default) = resolve_rules(&sub.rules, &self.rules, &sub.default)?;
                        let trim_chars = sub.trim.as_ref().map(|t| t.chars().collect());
                        let code = sub.code.as_bytes().first().copied().unwrap_or(b' ');
                        let (pattern, pattern_source) = compile_optional_pattern(&sub.pattern)?;
                        let container = Record::marc_vec_container(&sub.target);
                        bindings.push(CompiledBinding {
                            code,
                            target_path: sub.target.clone(),
                            resolved,
                            container,
                            slice: sub.slice.clone(),
                            trim_chars,
                            rules_entries,
                            rules_default,
                            pattern,
                            pattern_source,
                        });
                    }
                }

                let container = bindings.iter().find_map(|b| b.container.clone());
                if container.is_some() && bindings.iter().any(|b| b.container != container) {
                    return Err(ConfigError::MixedContainers(field_def.tag.clone()));
                }

                let mut defaults: Vec<(String, String)> = Vec::new();
                if let Some(kind) = field_def.field_type.as_deref().filter(|t| *t != "control") {
                    defaults.push(("kind".to_string(), kind.to_string()));
                }
                if let Some(map) = &field_def.defaults {
                    let mut entries: Vec<_> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    entries.sort();
                    defaults.extend(entries);
                }
                let base = match &container {
                    Some(c) => Some(c.clone()),
                    None if defaults.is_empty() => None,
                    None => {
                        let parent = |b: &CompiledBinding| b.target_path.rsplit_once('.').map(|(p, _)| p.to_string());
                        let base = bindings.first().and_then(parent);
                        if base.is_none() || bindings.iter().any(|b| parent(b) != base) {
                            return Err(ConfigError::MixedContainers(field_def.tag.clone()));
                        }
                        base
                    }
                };
                if let Some(base) = &base {
                    for (key, _) in &defaults {
                        if !Record::marc_has_path(&format!("{}.{}", base, key)) {
                            return Err(ConfigError::InvalidDefaults(format!("{} (tag {})", key, field_def.tag)));
                        }
                    }
                }

                fields.push(CompiledField {
                    tag_label: field_def.tag.clone(),
                    tag,
                    indicators,
                    defaults,
                    base,
                    fallback: field_def.fallback.unwrap_or(false),
                    reverse_enabled,
                    length: field_def.length,
                    mandatory: field_def.mandatory.unwrap_or(false),
                    control_target,
                    bindings,
                    container,
                });
            }
        }
        let mut leader_positions = Vec::new();
        for lp in &self.leader {
            let (rules_entries, rules_default) = resolve_rules(&lp.rules, &self.rules, &None)?;
            let (pattern, pattern_source) = compile_optional_pattern(&lp.pattern)?;
            leader_positions.push(CompiledLeaderPosition {
                position: lp.position,
                length: lp.length,
                target: lp.target.clone(),
                rules_entries,
                rules_default,
                default_raw: lp.default_raw.clone(),
                pattern,
                pattern_source,
            });
        }

        let mut directory_map = *b"4500";
        if let Some(dm) = &self.directory_map {
            let bytes = dm.as_bytes();
            let len = bytes.len().min(4);
            directory_map[..len].copy_from_slice(&bytes[..len]);
            for byte in &mut directory_map[len..] {
                *byte = b' ';
            }
        }

        let encoding_indicator = self.encoding_indicator.as_ref().map(|ei| CompiledEncodingIndicator {
            leader_position: ei.leader_position,
            tag: ei.tag.as_ref().map(|t| parse_tag(t)),
            subfield: ei.subfield.as_ref().and_then(|s| s.as_bytes().first().copied()),
            slice: ei.slice.clone(),
            rules: ei.rules.clone(),
            default_raw: ei.default_raw.clone(),
        });

        check_fallbacks(&fields)?;
        self.check_written_back(&fields)?;

        Ok(CompiledConfig {
            name: self.name.clone(),
            leader_positions,
            directory_map,
            encoding_indicator,
            fields,
        })
    }

    /// A field that is not written back (`"reverse": false`) reads targets that
    /// another field writes, or declares the loss with `"lossy": true`.
    fn check_written_back(&self, fields: &[CompiledField]) -> Result<(), ConfigError> {
        let mut written: std::collections::HashSet<String> = std::collections::HashSet::new();
        for f in fields.iter().filter(|f| f.reverse_enabled) {
            written.extend(f.control_target.iter().map(|ct| ct.target_path.clone()));
            written.extend(f.bindings.iter().map(|b| b.target_path.clone()));
            if let Some(base) = &f.base {
                written.extend(f.defaults.iter().map(|(k, _)| format!("{}.{}", base, k)));
            }
        }
        for field_def in self.blocks.iter().flat_map(|b| &b.fields) {
            if field_def.reverse.unwrap_or(true) || field_def.lossy.unwrap_or(false) {
                continue;
            }
            let targets = field_def.target.iter().chain(field_def.subfields.iter().flatten().map(|s| &s.target));
            for target in targets {
                if !written.contains(target) {
                    return Err(ConfigError::InvalidField(
                        field_def.tag.clone(),
                        format!("{} is read but no field writes it back: write it, or declare \"lossy\": true with a \"note\"", target),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Structural rules of the dictionary: well-formed tags and codes, slices
    /// inside their field, no two written slices on the same bytes, no binding
    /// listed twice.
    fn check_layout(&self) -> Result<(), ConfigError> {
        let invalid = |tag: &str, reason: String| Err(ConfigError::InvalidField(tag.to_string(), reason));
        let span = |s: &SliceDef| (s.offset, s.offset + s.length);
        let overlap = |spans: &mut Vec<LabeledSpan>| -> Option<(String, String)> {
            spans.sort();
            spans.windows(2).find(|w| w[1].0 .0 < w[0].0 .1).map(|w| (w[0].1.clone(), w[1].1.clone()))
        };

        let mut leader_spans: Vec<LabeledSpan> = Vec::new();
        for lp in &self.leader {
            if lp.length == 0 || lp.position + lp.length > 24 {
                return invalid("leader", format!("position {} length {} is outside the 24-byte leader", lp.position, lp.length));
            }
            leader_spans.push(((lp.position, lp.position + lp.length), lp.target.clone()));
        }
        if let Some((a, b)) = overlap(&mut leader_spans) {
            return invalid("leader", format!("{} and {} overlap", a, b));
        }

        let mut control_spans: HashMap<&str, Vec<LabeledSpan>> = HashMap::new();
        for field_def in self.blocks.iter().flat_map(|b| &b.fields) {
            let tag = field_def.tag.as_str();
            if tag.len() != 3 || !tag.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return invalid(tag, "a tag is 3 ASCII letters or digits".into());
            }
            let writes = field_def.reverse.unwrap_or(true);
            let fits = |s: &SliceDef| s.length > 0 && field_def.length.is_none_or(|len| s.offset + s.length <= len);

            if let Some(slice) = &field_def.slice {
                if !fits(slice) {
                    return invalid(tag, format!("slice {}+{} is outside length {:?}", slice.offset, slice.length, field_def.length));
                }
                if writes && field_def.field_type.as_deref() == Some("control") {
                    control_spans.entry(tag).or_default().push((span(slice), field_def.target.clone().unwrap_or_default()));
                }
            }

            let mut seen: Vec<(&str, &str, Option<Span>)> = Vec::new();
            let mut by_code: HashMap<&str, (Vec<LabeledSpan>, usize)> = HashMap::new();
            for sub in field_def.subfields.iter().flatten() {
                if sub.code.len() != 1 || !sub.code.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return invalid(tag, format!("subfield code {:?} is not one ASCII letter or digit", sub.code));
                }
                let key = (sub.code.as_str(), sub.target.as_str(), sub.slice.as_ref().map(span));
                if seen.contains(&key) {
                    return invalid(tag, format!("${} → {} is listed twice", sub.code, sub.target));
                }
                seen.push(key);
                let entry = by_code.entry(sub.code.as_str()).or_default();
                match &sub.slice {
                    Some(slice) => {
                        if !fits(slice) {
                            return invalid(tag, format!("${} slice {}+{} is outside length {:?}", sub.code, slice.offset, slice.length, field_def.length));
                        }
                        entry.0.push((span(slice), sub.target.clone()));
                    }
                    None => entry.1 += 1,
                }
            }
            if writes {
                let mut codes: Vec<_> = by_code.into_iter().collect();
                codes.sort_by(|a, b| a.0.cmp(b.0));
                for (code, (mut spans, unsliced)) in codes {
                    if !spans.is_empty() && unsliced > 0 {
                        return invalid(tag, format!("${} mixes positional slices and whole values", code));
                    }
                    if let Some((a, b)) = overlap(&mut spans) {
                        return invalid(tag, format!("${} slices for {} and {} overlap", code, a, b));
                    }
                }
            }
        }
        let mut tags: Vec<_> = control_spans.into_iter().collect();
        tags.sort_by(|a, b| a.0.cmp(b.0));
        for (tag, mut spans) in tags {
            if let Some((a, b)) = overlap(&mut spans) {
                return invalid(tag, format!("slices for {} and {} overlap", a, b));
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut table_names: Vec<&String> = self.rules.keys().collect();
        table_names.sort();
        for name in table_names {
            check_table(name, &self.rules[name].entries)?;
        }
        for lp in &self.leader {
            check_rules_ref(&format!("leader {}", lp.target), &lp.rules)?;
        }
        self.check_layout()?;
        let mut seen_tags = HashMap::new();
        for block in &self.blocks {
            for field_def in &block.fields {
                // Check for duplicate tags (warning-level, not fatal)
                let count = seen_tags.entry(field_def.tag.clone()).or_insert(0u32);
                *count += 1;

                let is_control = field_def.field_type.as_deref() == Some("control");

                check_rules_ref(&format!("{} {}", field_def.tag, field_def.target.as_deref().unwrap_or("")), &field_def.rules)?;
                for sub in field_def.subfields.iter().flatten() {
                    check_rules_ref(&format!("{}${} {}", field_def.tag, sub.code, sub.target), &sub.rules)?;
                }

                if is_control {
                    if let Some(target) = &field_def.target {
                        resolve_path(target)?;
                    }
                    compile_optional_pattern(&field_def.pattern)?;
                    if let Some(RulesRef::Ref(name)) = &field_def.rules {
                        if !self.rules.contains_key(name) {
                            return Err(ConfigError::UnknownRulesRef(name.clone()));
                        }
                    }
                }

                if let Some(subs) = &field_def.subfields {
                    for sub in subs {
                        resolve_path(&sub.target)?;
                        compile_optional_pattern(&sub.pattern)?;
                        if let Some(RulesRef::Ref(name)) = &sub.rules {
                            if !self.rules.contains_key(name) {
                                return Err(ConfigError::UnknownRulesRef(name.clone()));
                            }
                        }
                    }
                }
            }
        }
        for lp in &self.leader {
            compile_optional_pattern(&lp.pattern)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Leader field accessors
// ---------------------------------------------------------------------------

fn set_leader_field(leader: &mut Leader, target: &str, value: &str) {
    match target {
        "status" => leader.status = RecordStatus::from_rule_value(value),
        "record_type" => leader.record_type = RecordType::from_rule_value(value),
        "bibliographic_level" => leader.bibliographic_level = BibliographicLevel::from_rule_value(value),
        "encoding_level" => leader.encoding_level = Some(value.to_string()),
        "descriptive_cataloging_form" => leader.descriptive_cataloging_form = Some(value.to_string()),
        other => {
            leader.extra.insert(other.to_string(), value.to_string());
        }
    }
}

fn record_push_pattern_issue(rec: &mut Record, tag: &str, subfield: Option<char>, target_path: &str, value: &str, pattern: &str) {
    rec.valid = false;
    let mut v = value.to_string();
    if v.len() > 500 {
        v.truncate(500);
        v.push('…');
    }
    rec.validation_issues.push(RecordValidationIssue {
        tag: tag.to_string(),
        subfield,
        target_path: target_path.to_string(),
        value: v,
        pattern: pattern.to_string(),
    });
}

/// Record a missing mandatory field (dictionary `"mandatory": true`).
/// Uses an empty `pattern` to distinguish it from a pattern mismatch.
fn record_push_missing_mandatory(rec: &mut Record, tag: &str) {
    rec.valid = false;
    rec.validation_issues.push(RecordValidationIssue {
        tag: tag.to_string(),
        subfield: None,
        target_path: String::new(),
        value: String::new(),
        pattern: String::new(),
    });
}

fn get_leader_field(leader: &Leader, target: &str) -> Option<String> {
    match target {
        "status" => Some(leader.status.to_rule_value()),
        "record_type" => Some(leader.record_type.to_rule_value()),
        "bibliographic_level" => Some(leader.bibliographic_level.to_rule_value()),
        "encoding_level" => leader.encoding_level.clone(),
        "descriptive_cataloging_form" => leader.descriptive_cataloging_form.clone(),
        other => leader.extra.get(other).cloned(),
    }
}

// ---------------------------------------------------------------------------
// Forward mapping: raw -> Record
// ---------------------------------------------------------------------------

impl CompiledConfig {
    pub fn to_record(&self, encoding: &Encoding, raw: &RawRecord<'_>) -> Result<Record, MarcError> {
        let mut rec = Record {
            encoding: Some(*encoding),
            ..Record::default()
        };
        let mut extras = RawExtras {
            format: self.name.clone(),
            ..RawExtras::default()
        };

        if let Ok(leader_bytes) = raw.leader() {
            for lp in &self.leader_positions {
                let end = (lp.position + lp.length).min(leader_bytes.len());
                if lp.position >= end {
                    continue;
                }
                let raw_str = std::str::from_utf8(&leader_bytes[lp.position..end]).unwrap_or("").trim();
                if raw_str.is_empty() {
                    continue;
                }
                let translated = forward_translate(raw_str, &lp.rules_entries, &lp.rules_default);
                if let (Some(ref re), Some(ref src)) = (&lp.pattern, &lp.pattern_source) {
                    if !re.is_match(&translated) {
                        record_push_pattern_issue(&mut rec, "leader", None, &lp.target, &translated, src);
                        continue;
                    }
                }
                set_leader_field(&mut rec.leader, &lp.target, &translated);
            }
        }

        let raw_fields = raw.fields()?;
        let present_tags: std::collections::HashSet<[u8; 3]> = raw_fields
            .iter()
            .map(|f| match f {
                RawField::Control { tag, .. } | RawField::Data { tag, .. } => *tag,
            })
            .collect();

        for raw_field in &raw_fields {
            let field_tag = match raw_field {
                RawField::Control { tag, .. } | RawField::Data { tag, .. } => *tag,
            };
            // `Vec<Struct>` elements started by this occurrence of the tag: one
            // occurrence makes exactly one element, whichever subfields it carries.
            let mut started: std::collections::HashSet<&str> = std::collections::HashSet::new();
            if !self.fields.iter().any(|c| c.tag == field_tag) {
                extras.fields.push(extra_field(encoding, raw_field));
                continue;
            }
            let tag_label = String::from_utf8_lossy(&field_tag).into_owned();
            // Subfield codes the dictionary binds for this tag: anything else the
            // field carries has no typed projection and is kept verbatim.
            let consumed_codes: std::collections::HashSet<u8> = self.fields.iter().filter(|c| c.tag == field_tag).flat_map(|c| c.bindings.iter().map(|b| b.code)).collect();
            match raw_field {
                RawField::Control { .. } => {
                    // A control field whose tag has no `control_target` is kept whole.
                    if !self.fields.iter().any(|c| c.tag == field_tag && c.control_target.is_some()) {
                        extras.fields.push(extra_field(encoding, raw_field));
                    }
                }
                RawField::Data { indicators, body, .. } => {
                    extras.indicators.entry(tag_label.clone()).or_default().push(indicators.iter().map(|&b| b as char).collect());
                    let leftovers: Vec<RawSubfield> = extract_subfields(encoding, body)
                        .into_iter()
                        .filter(|(code, _)| !consumed_codes.contains(code))
                        .map(|(code, value)| RawSubfield { code: code as char, value })
                        .collect();
                    // One group per occurrence, even empty, so that group `n`
                    // always belongs to occurrence `n` of the tag.
                    extras.unmapped_subfields.entry(tag_label.clone()).or_default().push(leftovers);
                }
            }
            for compiled in &self.fields {
                if compiled.tag != field_tag {
                    continue;
                }
                match raw_field {
                    RawField::Control { data, .. } => {
                        if let Some(ct) = &compiled.control_target {
                            let text = match encoding.decode(data) {
                                Ok(t) => t,
                                Err(_) => continue,
                            };
                            // Control fields carry their ISO2709 field terminator
                            // (0x1E); strip it before slicing/validating.
                            let text = text.trim_end_matches('\u{1e}');
                            let sliced = apply_slice(text, &ct.slice);
                            let trimmed = sliced.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            let translated = forward_translate(trimmed, &ct.rules_entries, &ct.rules_default);
                            if let (Some(ref re), Some(ref src)) = (&ct.pattern, &ct.pattern_source) {
                                if !re.is_match(&translated) {
                                    record_push_pattern_issue(&mut rec, &compiled.tag_label, None, &ct.target_path, &translated, src);
                                    continue;
                                }
                            }
                            (ct.resolved.setter)(&mut rec, &translated);
                        }
                    }
                    RawField::Data { body, .. } => {
                        let subfield_values = extract_subfields(encoding, body);
                        for binding in &compiled.bindings {
                            for (code, raw_value) in &subfield_values {
                                if *code != binding.code {
                                    continue;
                                }
                                let sliced = apply_slice(raw_value, &binding.slice);
                                let trimmed = apply_trim(&sliced, &binding.trim_chars);
                                let trimmed = trimmed.trim();
                                if trimmed.is_empty() {
                                    continue;
                                }
                                let translated = forward_translate(trimmed, &binding.rules_entries, &binding.rules_default);

                                if let (Some(ref re), Some(ref src)) = (&binding.pattern, &binding.pattern_source) {
                                    if !re.is_match(&translated) {
                                        record_push_pattern_issue(&mut rec, &compiled.tag_label, Some(*code as char), &binding.target_path, &translated, src);
                                        continue;
                                    }
                                }

                                if let Some(base) = &compiled.base {
                                    if started.insert(base.as_str()) {
                                        start_element(&mut rec, compiled, base);
                                    }
                                }
                                if binding.container.is_some() {
                                    rec.marc_set_in_last(&binding.target_path, &translated);
                                } else {
                                    // Several raw fields can feed the same scalar list
                                    // (e.g. MARC21 008/35-37 and 041 $a both map to
                                    // `coded.languages`); skip values already present so
                                    // the list is not duplicated.
                                    if matches!(binding.resolved.kind, PathKind::VecPush) {
                                        if let Some(getter) = &binding.resolved.vec_getter {
                                            if getter(&rec).iter().any(|existing| existing == &translated) {
                                                continue;
                                            }
                                        }
                                    }
                                    (binding.resolved.setter)(&mut rec, &translated);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Keep indicators only for tags where some occurrence departs from the
        // dictionary: the others are rebuilt from it anyway.
        extras.indicators.retain(|tag, occurrences| {
            let expected: String = self
                .fields
                .iter()
                .find(|c| c.tag_label == *tag)
                .map(|c| c.indicators.iter().map(|&b| b as char).collect())
                .unwrap_or_default();
            occurrences.iter().any(|o| *o != expected)
        });
        extras.unmapped_subfields.retain(|_, groups| groups.iter().any(|g| !g.is_empty()));
        if !extras.indicators.is_empty() || !extras.fields.is_empty() || !extras.unmapped_subfields.is_empty() {
            rec.raw_extras = Some(extras);
        }

        // Mandatory field presence check: fields flagged `"mandatory": true`
        // in the dictionary must be present in the raw record.
        let mut reported_tags: std::collections::HashSet<[u8; 3]> = std::collections::HashSet::new();
        for compiled in &self.fields {
            if compiled.mandatory && !present_tags.contains(&compiled.tag) && reported_tags.insert(compiled.tag) {
                record_push_missing_mandatory(&mut rec, &compiled.tag_label);
            }
        }

        Ok(rec)
    }

    // -----------------------------------------------------------------------
    // Reverse mapping: Record -> raw
    // -----------------------------------------------------------------------

    pub fn to_raw(&self, encoding: &Encoding, record: &Record) -> Result<OwnedRawRecord, MarcError> {
        let mut fields: Vec<([u8; 3], ReverseFieldData)> = Vec::new();

        for compiled in &self.fields {
            if !compiled.reverse_enabled {
                continue;
            }

            // Control field
            if let Some(ct) = &compiled.control_target {
                let value = if let Some(getter) = &ct.resolved.option_getter {
                    getter(record)
                } else if let Some(getter) = &ct.resolved.vec_getter {
                    getter(record).into_iter().next()
                } else {
                    None
                };
                if let Some(val) = value {
                    if !val.trim().is_empty() {
                        let raw_val = reverse_translate(&val, &ct.rules_entries);
                        let output = place_in_slice(&raw_val, &ct.slice, ct.length);
                        fields.push((compiled.tag, ReverseFieldData::Control(output)));
                    }
                }
                continue;
            }

            // Data field with subfield bindings
            if compiled.bindings.is_empty() {
                continue;
            }

            // Vec<Struct>: one field per element, each subfield read from that element.
            if let Some(container) = &compiled.container {
                fields.extend(self.reverse_vec_struct(record, compiled, container));
                continue;
            }

            // Determine if this is a Vec-of-scalars field by checking the first binding
            let first_binding = &compiled.bindings[0];
            let is_vec = matches!(first_binding.resolved.kind, PathKind::VecStructCreator | PathKind::VecPush);

            if is_vec {
                let count = first_binding.resolved.vec_getter.as_ref().map(|g| g(record).len()).unwrap_or(0);

                for idx in 0..count {
                    let mut subfields: Vec<(u8, String)> = Vec::new();
                    for binding in &compiled.bindings {
                        let values: Vec<String> = if let Some(g) = &binding.resolved.vec_getter { g(record) } else { Vec::new() };
                        if let Some(val) = values.get(idx) {
                            if !val.trim().is_empty() {
                                let raw_val = reverse_translate(val, &binding.rules_entries);
                                subfields.push((binding.code, raw_val));
                            }
                        }
                    }
                    if !subfields.is_empty() {
                        fields.push((
                            compiled.tag,
                            ReverseFieldData::Data {
                                ind1: compiled.indicators[0],
                                ind2: compiled.indicators[1],
                                subfields,
                            },
                        ));
                    }
                }
            } else {
                // Option or flat fields
                if !self.accepts(record, compiled, None) {
                    continue;
                }
                let mut subfields: Vec<(u8, String)> = Vec::new();
                let mut slice_buffers: HashMap<u8, Vec<u8>> = HashMap::new();
                for binding in &compiled.bindings {
                    let val = if let Some(g) = &binding.resolved.option_getter {
                        g(record)
                    } else if let Some(g) = &binding.resolved.vec_getter {
                        let vals = g(record);
                        for v in &vals {
                            if !v.trim().is_empty() {
                                let raw_val = reverse_translate(v, &binding.rules_entries);
                                subfields.push((binding.code, raw_val));
                            }
                        }
                        continue;
                    } else {
                        None
                    };
                    if let Some(v) = val {
                        if !v.trim().is_empty() {
                            let raw_val = reverse_translate(&v, &binding.rules_entries);
                            if let Some(ref slice) = binding.slice {
                                let field_len = compiled.length.unwrap_or(slice.offset + slice.length).max(slice.offset + slice.length);
                                let buf = slice_buffers.entry(binding.code).or_insert_with(|| vec![b' '; field_len]);
                                let bytes = raw_val.as_bytes();
                                let len = bytes.len().min(slice.length);
                                buf[slice.offset..slice.offset + len].copy_from_slice(&bytes[..len]);
                            } else {
                                subfields.push((binding.code, raw_val));
                            }
                        }
                    }
                }
                for (code, buf) in slice_buffers {
                    subfields.push((code, String::from_utf8_lossy(&buf).into_owned()));
                }
                if !subfields.is_empty() {
                    fields.push((
                        compiled.tag,
                        ReverseFieldData::Data {
                            ind1: compiled.indicators[0],
                            ind2: compiled.indicators[1],
                            subfields,
                        },
                    ));
                }
            }
        }

        if let Some(extras) = record.raw_extras.as_ref().filter(|e| e.format == self.name) {
            let dictionary_indicators = |tag: &[u8; 3]| self.fields.iter().find(|c| c.tag == *tag).map(|c| (c.indicators[0], c.indicators[1]));
            restore_extras(&mut fields, extras, &dictionary_indicators);
        }

        merge_control_fields(&mut fields);
        // Tag order (stable: occurrences of a tag keep their order).
        fields.sort_by_key(|(tag, _)| *tag);

        let mut reverse_positions: Vec<(usize, usize, String)> = Vec::new();
        for lp in &self.leader_positions {
            if let Some(value) = get_leader_field(&record.leader, &lp.target) {
                let raw_val = reverse_translate(&value, &lp.rules_entries);
                reverse_positions.push((lp.position, lp.length, raw_val));
            } else if let Some(default) = &lp.default_raw {
                reverse_positions.push((lp.position, lp.length, default.clone()));
            }
        }

        let layout = LeaderLayout {
            reverse_positions: &reverse_positions,
            directory_map: &self.directory_map,
        };

        let mut raw = build_iso2709(encoding, &fields, &layout)?;
        self.apply_encoding_indicator(&mut raw, encoding)?;
        Ok(raw)
    }

    fn apply_encoding_indicator(&self, raw: &mut OwnedRawRecord, encoding: &Encoding) -> Result<(), MarcError> {
        let ei = match &self.encoding_indicator {
            Some(ei) => ei,
            None => return Ok(()),
        };

        let encoding_name = encoding_to_name(encoding);
        let raw_value = ei
            .rules
            .iter()
            .find(|r| r.encoding == encoding_name)
            .map(|r| r.raw.clone())
            .or_else(|| ei.default_raw.clone())
            .unwrap_or_default();

        if let Some(pos) = ei.leader_position {
            let data = raw.data_mut();
            if pos < data.len() {
                let bytes = raw_value.as_bytes();
                let len = bytes.len().min(data.len() - pos);
                data[pos..pos + len].copy_from_slice(&bytes[..len]);
            }
        } else if let Some(tag) = &ei.tag {
            let subfield_code = ei.subfield.unwrap_or(b'a');
            patch_field_subfield_slice(raw, tag, subfield_code, &ei.slice, raw_value.as_bytes())?;
        }

        Ok(())
    }
}

fn encoding_to_name(encoding: &Encoding) -> &'static str {
    match encoding {
        Encoding::Utf8 => "utf8",
        Encoding::Marc8 => "marc8",
        Encoding::Iso5426 => "iso5426",
        Encoding::Other(enc) => {
            if *enc == encoding_rs::ISO_8859_2 {
                "iso8859_2"
            } else if *enc == encoding_rs::ISO_8859_3 {
                "iso8859_3"
            } else if *enc == encoding_rs::ISO_8859_5 {
                "iso8859_5"
            } else {
                "unknown"
            }
        }
    }
}

fn patch_field_subfield_slice(raw: &mut OwnedRawRecord, tag: &[u8; 3], subfield_code: u8, slice: &Option<SliceDef>, patch_bytes: &[u8]) -> Result<(), MarcError> {
    let data = raw.data_mut();
    if data.len() < 24 {
        return Err(MarcError::InvalidRecord("record shorter than leader"));
    }
    let base_addr = std::str::from_utf8(&data[12..17])
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .ok_or(MarcError::InvalidRecord("invalid base address"))?;

    let mut dir_pos = 24;
    while dir_pos + 12 <= data.len() && data[dir_pos] != 0x1E {
        let entry_tag = &data[dir_pos..dir_pos + 3];
        if entry_tag == tag {
            let field_len = std::str::from_utf8(&data[dir_pos + 3..dir_pos + 7]).ok().and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(0);
            let field_offset = std::str::from_utf8(&data[dir_pos + 7..dir_pos + 12]).ok().and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(0);
            let abs_start = base_addr + field_offset;
            let abs_end = (abs_start + field_len).min(data.len());

            let body_start = abs_start + 2;
            let mut pos = body_start;
            while pos < abs_end {
                if data[pos] == 0x1F {
                    if pos + 1 >= abs_end {
                        break;
                    }
                    let code = data[pos + 1];
                    let sf_start = pos + 2;
                    let mut sf_end = sf_start;
                    while sf_end < abs_end && data[sf_end] != 0x1F && data[sf_end] != 0x1E {
                        sf_end += 1;
                    }
                    if code == subfield_code {
                        match slice {
                            Some(s) => {
                                let target = sf_start + s.offset;
                                let len = patch_bytes.len().min(s.length);
                                if target + len <= abs_end {
                                    data[target..target + len].copy_from_slice(&patch_bytes[..len]);
                                }
                            }
                            None => {
                                let len = patch_bytes.len().min(sf_end - sf_start);
                                data[sf_start..sf_start + len].copy_from_slice(&patch_bytes[..len]);
                            }
                        }
                        return Ok(());
                    }
                    pos = sf_end;
                } else if data[pos] == 0x1E {
                    break;
                } else {
                    pos += 1;
                }
            }
        }
        dir_pos += 12;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn extract_subfields(encoding: &Encoding, body: &[u8]) -> Vec<(u8, String)> {
    let mut result = Vec::new();
    let mut pos = 0;
    while pos < body.len() {
        if body[pos] == 0x1F {
            if pos + 1 >= body.len() {
                break;
            }
            let code = body[pos + 1];
            let start = pos + 2;
            let mut end = start;
            while end < body.len() && body[end] != 0x1F && body[end] != 0x1E {
                end += 1;
            }
            if let Ok(text) = encoding.decode(&body[start..end]) {
                result.push((code, text.into_owned()));
            }
            pos = end;
        } else if body[pos] == 0x1E {
            break;
        } else {
            pos += 1;
        }
    }
    result
}

fn apply_slice(text: &str, slice: &Option<SliceDef>) -> String {
    match slice {
        None => text.to_string(),
        Some(s) => {
            let end = s.offset.saturating_add(s.length);
            if end <= text.len() {
                // `get` avoids panicking when the byte range falls inside a
                // multi-byte UTF-8 character (fixed-length coded fields are
                // normally ASCII, but malformed input must not crash).
                text.get(s.offset..end).map(str::to_string).unwrap_or_default()
            } else {
                String::new()
            }
        }
    }
}

fn apply_trim(text: &str, trim_chars: &Option<Vec<char>>) -> String {
    match trim_chars {
        None => text.to_string(),
        Some(chars) => {
            let pat: &[char] = chars;
            text.trim_matches(pat).trim().to_string()
        }
    }
}

fn place_in_slice(value: &str, slice: &Option<SliceDef>, total_length: Option<usize>) -> String {
    match slice {
        None => value.to_string(),
        Some(s) => {
            let total = total_length.unwrap_or(s.offset + s.length).max(s.offset + s.length);
            let mut buf = vec![b' '; total];
            let bytes = value.as_bytes();
            let len = bytes.len().min(s.length);
            buf[s.offset..s.offset + len].copy_from_slice(&bytes[..len]);
            String::from_utf8_lossy(&buf).into_owned()
        }
    }
}

fn merge_control_fields(fields: &mut Vec<([u8; 3], ReverseFieldData)>) {
    let mut merged: HashMap<[u8; 3], Vec<u8>> = HashMap::new();
    let mut other: Vec<([u8; 3], ReverseFieldData)> = Vec::new();

    for (tag, data) in fields.drain(..) {
        match data {
            ReverseFieldData::Control(val) => {
                let bytes = val.as_bytes();
                let buf = merged.entry(tag).or_insert_with(|| vec![b' '; bytes.len()]);
                if buf.len() < bytes.len() {
                    buf.resize(bytes.len(), b' ');
                }
                for (i, &b) in bytes.iter().enumerate() {
                    if b != b' ' {
                        buf[i] = b;
                    }
                }
            }
            other_data => other.push((tag, other_data)),
        }
    }

    *fields = other;
    for (tag, buf) in merged {
        fields.push((tag, ReverseFieldData::Control(String::from_utf8_lossy(&buf).into_owned())));
    }
}

impl CompiledConfig {
    /// Record → raw for a field filling a `Vec<Struct>`: one occurrence of the tag
    /// per element the field accepts, its subfields read from that element only.
    fn reverse_vec_struct(&self, record: &Record, compiled: &CompiledField, container: &str) -> Vec<([u8; 3], ReverseFieldData)> {
        let columns: Vec<Vec<Vec<String>>> = compiled.bindings.iter().map(|b| record.marc_get_vec_aligned(&b.target_path).unwrap_or_default()).collect();
        let count = columns.iter().map(Vec::len).max().unwrap_or(0);
        debug_assert!(columns.iter().all(|c| c.len() == count), "bindings of {} disagree on {} length", compiled.tag_label, container);

        let mut result = Vec::new();
        for idx in 0..count {
            if !self.accepts(record, compiled, Some(idx)) {
                continue;
            }
            let mut subfields: Vec<(u8, String)> = Vec::new();
            let mut slice_buffers: Vec<(u8, Vec<u8>)> = Vec::new();
            for (binding, column) in compiled.bindings.iter().zip(&columns) {
                let Some(values) = column.get(idx) else { continue };
                for v in values {
                    if v.trim().is_empty() {
                        continue;
                    }
                    let raw_val = reverse_translate(v, &binding.rules_entries);
                    match &binding.slice {
                        Some(slice) => {
                            let field_len = compiled.length.unwrap_or(slice.offset + slice.length).max(slice.offset + slice.length);
                            let pos = match slice_buffers.iter().position(|(c, _)| *c == binding.code) {
                                Some(pos) => pos,
                                None => {
                                    slice_buffers.push((binding.code, vec![b' '; field_len]));
                                    slice_buffers.len() - 1
                                }
                            };
                            let buf = &mut slice_buffers[pos].1;
                            let bytes = raw_val.as_bytes();
                            let len = bytes.len().min(slice.length);
                            buf[slice.offset..slice.offset + len].copy_from_slice(&bytes[..len]);
                        }
                        None => subfields.push((binding.code, raw_val)),
                    }
                }
            }
            for (code, buf) in slice_buffers {
                subfields.push((code, String::from_utf8_lossy(&buf).into_owned()));
            }
            if !subfields.is_empty() {
                result.push((
                    compiled.tag,
                    ReverseFieldData::Data {
                        ind1: compiled.indicators[0],
                        ind2: compiled.indicators[1],
                        subfields,
                    },
                ));
            }
        }
        result
    }

    /// Whether the element of `compiled.base` (element `idx` of a `Vec<Struct>`, or
    /// the single structure when `idx` is None) goes to this field on write: it
    /// carries the field's defaults, or the field is the `fallback` of its base,
    /// the agent kind matches, and no other field of that base takes it.
    fn accepts(&self, record: &Record, compiled: &CompiledField, idx: Option<usize>) -> bool {
        if !compiled.fallback {
            return carries_defaults(record, compiled, idx);
        }
        if let Some((_, kind)) = compiled.defaults.iter().find(|(k, _)| k == "kind") {
            if default_value(record, compiled, "kind", idx).as_deref() != Some(kind.as_str()) {
                return false;
            }
        }
        !self
            .fields
            .iter()
            .any(|f| f.reverse_enabled && !f.fallback && f.base == compiled.base && carries_defaults(record, f, idx))
    }
}

/// At most one written `fallback` field per structure and agent kind, and only
/// on a field that fills a structure.
fn check_fallbacks(fields: &[CompiledField]) -> Result<(), ConfigError> {
    let mut seen: HashMap<(String, Option<String>), &str> = HashMap::new();
    for f in fields.iter().filter(|f| f.fallback && f.reverse_enabled) {
        let Some(base) = &f.base else {
            return Err(ConfigError::InvalidField(f.tag_label.clone(), "\"fallback\" needs a repeated structure or defaults".into()));
        };
        let kind = f.defaults.iter().find(|(k, _)| k == "kind").map(|(_, v)| v.clone());
        if let Some(other) = seen.insert((base.clone(), kind), &f.tag_label) {
            return Err(ConfigError::InvalidField(f.tag_label.clone(), format!("second \"fallback\" for {} (first: {})", base, other)));
        }
    }
    Ok(())
}

/// Value of `base.key` for element `idx` (or the single structure).
fn default_value(record: &Record, compiled: &CompiledField, key: &str, idx: Option<usize>) -> Option<String> {
    let path = format!("{}.{}", compiled.base.as_deref()?, key);
    match idx {
        Some(i) => record.marc_get_vec_aligned(&path)?.into_iter().nth(i)?.into_iter().next(),
        None => record.marc_get_option(&path),
    }
}

fn carries_defaults(record: &Record, compiled: &CompiledField, idx: Option<usize>) -> bool {
    compiled
        .defaults
        .iter()
        .all(|(key, expected)| default_value(record, compiled, key, idx).as_deref() == Some(expected.as_str()))
}

/// Starts the structure filled by one occurrence of `compiled`: a new element
/// of its `Vec<Struct>` (or the structure itself), then its defaults, the agent
/// kind first (setting it replaces the agent with an empty one of that kind).
/// Values from the subfields are set afterwards and override the defaults.
fn start_element(rec: &mut Record, compiled: &CompiledField, base: &str) {
    let in_vec = compiled.bindings.iter().any(|b| b.container.is_some());
    if in_vec {
        rec.marc_push_new(base);
    }
    for (key, value) in &compiled.defaults {
        let path = format!("{}.{}", base, key);
        if in_vec {
            rec.marc_set_in_last(&path, value);
        } else {
            rec.marc_set(&path, value);
        }
    }
}

/// Copy of a raw field whose tag the dictionary does not describe.
fn extra_field(encoding: &Encoding, raw_field: &RawField<'_>) -> RawExtraField {
    match raw_field {
        RawField::Control { tag, data } => RawExtraField::Control {
            tag: String::from_utf8_lossy(tag).into_owned(),
            value: encoding.decode(data).map(|t| t.trim_end_matches('\u{1e}').to_string()).unwrap_or_default(),
        },
        RawField::Data { tag, indicators, body } => RawExtraField::Data {
            tag: String::from_utf8_lossy(tag).into_owned(),
            indicators: indicators.iter().map(|&b| b as char).collect(),
            subfields: extract_subfields(encoding, body).into_iter().map(|(code, value)| RawSubfield { code: code as char, value }).collect(),
        },
    }
}

fn indicator_byte(c: Option<char>) -> u8 {
    c.filter(char::is_ascii).map(|c| c as u8).unwrap_or(b' ')
}

/// Indicators the dictionary gives a tag, if it describes it.
type IndicatorLookup<'a> = dyn Fn(&[u8; 3]) -> Option<(u8, u8)> + 'a;

/// Puts back what [`RawExtras`] kept: the indicators read for a tag, when it is
/// written as many times as it was read (otherwise they could land on the
/// wrong occurrence, and the dictionary's are kept), and the undescribed fields.
fn restore_extras(fields: &mut Vec<([u8; 3], ReverseFieldData)>, extras: &RawExtras, dictionary_indicators: &IndicatorLookup) {
    for (tag, occurrences) in &extras.indicators {
        let tag = parse_tag(tag);
        let written: Vec<&mut ReverseFieldData> = fields
            .iter_mut()
            .filter(|(t, _)| *t == tag)
            .map(|(_, d)| d)
            .filter(|d| matches!(d, ReverseFieldData::Data { .. }))
            .collect();
        if written.len() != occurrences.len() {
            continue;
        }
        for (data, inds) in written.into_iter().zip(occurrences) {
            if let ReverseFieldData::Data { ind1, ind2, .. } = data {
                let mut chars = inds.chars();
                *ind1 = indicator_byte(chars.next());
                *ind2 = indicator_byte(chars.next());
            }
        }
    }
    for extra in &extras.fields {
        match extra {
            RawExtraField::Control { tag, value } => fields.push((parse_tag(tag), ReverseFieldData::Control(value.clone()))),
            RawExtraField::Data { tag, indicators, subfields } => {
                let mut chars = indicators.chars();
                fields.push((
                    parse_tag(tag),
                    ReverseFieldData::Data {
                        ind1: indicator_byte(chars.next()),
                        ind2: indicator_byte(chars.next()),
                        subfields: subfields.iter().filter(|sf| sf.code.is_ascii()).map(|sf| (sf.code as u8, sf.value.clone())).collect(),
                    },
                ));
            }
        }
    }
    // Subfields the dictionary did not map on a described field: put them back
    // on the same occurrence, or emit them as their own field when the tag is
    // not written from the model at all.
    let subfields_of = |group: &Vec<RawSubfield>| -> Vec<(u8, String)> { group.iter().filter(|sf| sf.code.is_ascii()).map(|sf| (sf.code as u8, sf.value.clone())).collect() };
    for (tag, groups) in &extras.unmapped_subfields {
        let tag_bytes = parse_tag(tag);
        let written: Vec<usize> = fields
            .iter()
            .enumerate()
            .filter(|(_, (t, d))| *t == tag_bytes && matches!(d, ReverseFieldData::Data { .. }))
            .map(|(i, _)| i)
            .collect();
        if written.len() == groups.len() {
            for (i, group) in written.iter().zip(groups) {
                if let ReverseFieldData::Data { subfields, .. } = &mut fields[*i].1 {
                    subfields.extend(subfields_of(group));
                }
            }
        } else if written.is_empty() {
            let inds = extras.indicators.get(tag);
            for (n, group) in groups.iter().enumerate() {
                if group.is_empty() {
                    continue;
                }
                let (ind1, ind2) = inds
                    .and_then(|v| v.get(n))
                    .map(|s| {
                        let mut chars = s.chars();
                        (indicator_byte(chars.next()), indicator_byte(chars.next()))
                    })
                    .or_else(|| dictionary_indicators(&tag_bytes))
                    .unwrap_or((b' ', b' '));
                fields.push((
                    tag_bytes,
                    ReverseFieldData::Data {
                        ind1,
                        ind2,
                        subfields: subfields_of(group),
                    },
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public API: load JSON config and create engine
// ---------------------------------------------------------------------------

pub fn load_config(json: &str) -> Result<(CatalogConfig, CompiledConfig), ConfigError> {
    let config: CatalogConfig = serde_json::from_str(json).map_err(ConfigError::Json)?;
    config.validate()?;
    let compiled = config.compile()?;
    Ok((config, compiled))
}

#[cfg(test)]
mod tests {
    use super::*;

    static UNIMARC_JSON: &str = include_str!("../../resources/unimarc.json");
    static MARC21_JSON: &str = include_str!("../../resources/marc21.json");

    fn rule(raw: &str, value: &str, canonical: bool) -> TranslationRule {
        TranslationRule {
            raw: raw.into(),
            value: value.into(),
            canonical,
        }
    }

    #[test]
    fn table_rejects_duplicate_raw() {
        let err = check_table("t", &[rule("fre", "french", false), rule(" FRE", "francais", false)]).unwrap_err();
        assert!(matches!(err, ConfigError::DuplicateRaw(_, ref r) if r == " FRE"), "{}", err);
    }

    #[test]
    fn table_requires_one_canonical_per_shared_value() {
        let none = check_table("t", &[rule("fre", "french", false), rule("fra", "french", false)]).unwrap_err();
        assert!(matches!(none, ConfigError::AmbiguousReverse(..)), "{}", none);
        let two = check_table("t", &[rule("fre", "french", true), rule("fra", "French", true)]).unwrap_err();
        assert!(matches!(two, ConfigError::AmbiguousReverse(..)), "{}", two);
        assert!(check_table("t", &[rule("fra", "french", false), rule("fre", "french", true), rule("eng", "english", false)]).is_ok());
    }

    #[test]
    fn reverse_translate_prefers_canonical() {
        let entries = Some(vec![rule("fra", "french", false), rule("fre", "french", true)]);
        assert_eq!(reverse_translate("french", &entries), "fre");
        assert_eq!(reverse_translate("FRENCH", &entries), "fre");
        assert_eq!(reverse_translate("klingon", &entries), "klingon");
    }

    #[test]
    fn config_with_ambiguous_table_is_rejected() {
        let json = r#"{ "name": "x", "rules": { "l": { "entries": [
            { "raw": "fre", "value": "french" }, { "raw": "fra", "value": "french" } ] } }, "blocks": [] }"#;
        assert!(matches!(load_config(json), Err(ConfigError::AmbiguousReverse(..))));
    }

    /// Loads a dictionary made of `fields` (JSON array body) and `leader`.
    fn load_fields(fields: &str, leader: &str) -> Result<(CatalogConfig, CompiledConfig), ConfigError> {
        load_config(&format!(r#"{{ "name": "t", "leader": [{}], "blocks": [ {{ "id": "b", "fields": [{}] }} ] }}"#, leader, fields))
    }

    fn layout_error(fields: &str) -> String {
        match load_fields(fields, "") {
            Err(ConfigError::InvalidField(tag, reason)) => format!("{}: {}", tag, reason),
            Err(other) => panic!("expected InvalidField, got {}", other),
            Ok(_) => panic!("expected InvalidField for {}", fields),
        }
    }

    #[test]
    fn layout_rejects_malformed_tags_and_codes() {
        assert!(layout_error(r#"{ "tag": "20", "subfields": [] }"#).contains("3 ASCII"));
        assert!(layout_error(r#"{ "tag": "200", "subfields": [ { "code": "ab", "target": "description.title.main" } ] }"#).contains("subfield code"));
    }

    #[test]
    fn layout_rejects_slices_outside_the_field() {
        let e = layout_error(r#"{ "tag": "008", "type": "control", "length": 10, "slice": { "offset": 8, "length": 4 }, "target": "coded.date1" }"#);
        assert!(e.contains("outside length"), "{}", e);
        let e = layout_error(r#"{ "tag": "100", "length": 10, "subfields": [ { "code": "a", "slice": { "offset": 9, "length": 4 }, "target": "coded.date1" } ] }"#);
        assert!(e.contains("outside length"), "{}", e);
        assert!(matches!(load_fields("", r#"{ "position": 22, "length": 3, "target": "x" }"#), Err(ConfigError::InvalidField(..))));
    }

    #[test]
    fn layout_rejects_written_slices_on_the_same_bytes() {
        let control = r#"{ "tag": "008", "type": "control", "slice": { "offset": 7, "length": 4 }, "target": "coded.date1" },
            { "tag": "008", "type": "control", "slice": { "offset": 9, "length": 4 }, "target": "coded.date2" }"#;
        assert!(layout_error(control).contains("overlap"));
        let read_only = r#"{ "tag": "008", "type": "control", "slice": { "offset": 7, "length": 4 }, "target": "coded.date1" },
            { "tag": "008", "type": "control", "slice": { "offset": 9, "length": 4 }, "target": "coded.date2", "reverse": false, "lossy": true }"#;
        assert!(load_fields(read_only, "").is_ok(), "a slice that is not written may overlap");
        let sub = r#"{ "tag": "100", "subfields": [ { "code": "a", "slice": { "offset": 0, "length": 4 }, "target": "coded.date1" },
            { "code": "a", "slice": { "offset": 2, "length": 4 }, "target": "coded.date2" } ] }"#;
        assert!(layout_error(sub).contains("overlap"));
        let mixed = r#"{ "tag": "100", "subfields": [ { "code": "a", "slice": { "offset": 0, "length": 4 }, "target": "coded.date1" },
            { "code": "a", "target": "coded.date2" } ] }"#;
        assert!(layout_error(mixed).contains("mixes"));
    }

    #[test]
    fn layout_rejects_duplicate_bindings() {
        let e = layout_error(r#"{ "tag": "200", "subfields": [ { "code": "a", "target": "description.title.main" }, { "code": "a", "target": "description.title.main" } ] }"#);
        assert!(e.contains("listed twice"), "{}", e);
    }

    #[test]
    fn unwritten_targets_must_be_declared_lossy() {
        let read_only = r#"{ "tag": "686", "reverse": false, "subfields": [ { "code": "2", "target": "indexing.classifications.scheme" } ] }"#;
        assert!(layout_error(read_only).contains("lossy"));
        let declared = r#"{ "tag": "686", "reverse": false, "lossy": true, "note": "why", "subfields": [ { "code": "2", "target": "indexing.classifications.scheme" } ] }"#;
        assert!(load_fields(declared, "").is_ok());
        let written_by_defaults = r#"{ "tag": "676", "defaults": { "scheme": "dewey" }, "subfields": [ { "code": "a", "target": "indexing.classifications.number" } ] },
            { "tag": "686", "reverse": false, "subfields": [ { "code": "2", "target": "indexing.classifications.scheme" } ] }"#;
        assert!(load_fields(written_by_defaults, "").is_ok(), "a defaults key counts as written");
    }

    #[test]
    fn one_fallback_per_structure_and_kind() {
        let two = r#"{ "tag": "686", "fallback": true, "subfields": [ { "code": "a", "target": "indexing.classifications.number" } ] },
            { "tag": "687", "fallback": true, "subfields": [ { "code": "a", "target": "indexing.classifications.number" } ] }"#;
        assert!(layout_error(two).contains("second"));
        let kinds = r#"{ "tag": "701", "type": "person", "fallback": true, "subfields": [ { "code": "a", "target": "responsibility.added_entries.name" } ] },
            { "tag": "711", "type": "corporate_body", "fallback": true, "subfields": [ { "code": "a", "target": "responsibility.added_entries.name" } ] }"#;
        assert!(load_fields(kinds, "").is_ok(), "one fallback per agent kind");
        let flat = r#"{ "tag": "200", "fallback": true, "subfields": [ { "code": "a", "target": "description.title.main" } ] }"#;
        assert!(layout_error(flat).contains("fallback"));
    }

    #[test]
    fn unimarc_config_validates_and_compiles() {
        let (_, compiled) = load_config(UNIMARC_JSON).expect("unimarc config should compile");
        assert!(!compiled.fields.is_empty(), "should have compiled fields");
    }

    #[test]
    fn marc21_config_validates_and_compiles() {
        let (_, compiled) = load_config(MARC21_JSON).expect("marc21 config should compile");
        assert!(!compiled.fields.is_empty(), "should have compiled fields");
    }

    #[test]
    fn known_paths_resolve() {
        let paths = [
            // identification
            "identification.record_id",
            "identification.isbn.value",
            "identification.isbn.qualifying",
            "identification.issn.value",
            "identification.patent_numbers.number",
            "identification.patent_numbers.country",
            "identification.technical_report_numbers.value",
            "identification.publisher_numbers.value",
            "identification.publisher_numbers.source",
            "identification.codens.value",
            "identification.original_study_numbers.value",
            "identification.government_document_numbers.value",
            "identification.report_numbers.value",
            "identification.national_bibliography_numbers",
            "identification.system_control_numbers",
            // coded
            "coded.languages",
            "coded.original_languages",
            "coded.country",
            "coded.publication_dates",
            "coded.target_audience",
            "coded.geographic_area_codes",
            "coded.time_period_codes",
            "coded.date_entered_on_file",
            "coded.type_of_date",
            "coded.date1",
            "coded.date2",
            "coded.government_publication",
            "coded.modified_record",
            "coded.cataloging_language",
            "coded.transliteration_code",
            "coded.character_set",
            "coded.additional_character_set",
            "coded.script_of_title",
            "coded.place_of_publication_code",
            "coded.cataloging_source_code",
            // description
            "description.title.main",
            "description.title.subtitle",
            "description.title.parallel",
            "description.title.responsibility",
            "description.title.medium",
            "description.title.number_of_part",
            "description.title.name_of_part",
            "description.edition",
            "description.publication.place",
            "description.publication.publisher",
            "description.publication.date",
            "description.publication.manufacture_place",
            "description.publication.manufacturer",
            "description.publication.manufacture_date",
            "description.physical_description.extent",
            "description.series.title",
            "description.series.volume",
            "description.series.issn",
            "description.varying_titles.title",
            "description.varying_titles.remainder",
            "description.frequency",
            // notes
            "notes.items.text",
            "notes.items.note_type",
            // links
            "links.records.identifier",
            "links.records.link_type",
            "links.records.title",
            "links.records.edition",
            "links.records.qualifier",
            "links.records.issn",
            "links.records.volume",
            "links.records.relationship_info",
            // associated titles
            "associated_titles.uniform_title.main",
            "associated_titles.key_title.main",
            "associated_titles.former_titles.main",
            "associated_titles.variant_titles.main",
            "associated_titles.abbreviated_title",
            // indexing
            "indexing.subjects.value",
            "indexing.subjects.heading_type",
            "indexing.classifications.number",
            "indexing.classifications.scheme",
            "indexing.uncontrolled_terms",
            // international
            "international.cataloging_sources.country",
            "international.cataloging_sources.agency",
            "international.cataloging_sources.transcribing_agency",
            "international.cataloging_sources.modifying_agencies",
            "international.cataloging_sources.cataloging_language",
            "international.cataloging_sources.describing_conventions",
            "international.holding_institutions",
            "international.location_call_numbers.location",
            "international.location_call_numbers.shelving_location",
            "international.location_call_numbers.classification_part",
            "international.location_call_numbers.country_code",
            "international.electronic_locations.uri",
            // local
            "local.items.library",
            "local.items.barcode",
            // responsibility (agent paths)
            "responsibility.main_entry.name",
            "responsibility.main_entry.forename",
            "responsibility.main_entry.dates",
            "responsibility.main_entry.numeration",
            "responsibility.main_entry.titles_associated",
            "responsibility.main_entry.fuller_form",
            "responsibility.main_entry.relator",
            "responsibility.main_entry.subordinate_unit",
            "responsibility.main_entry.location",
            "responsibility.main_entry.date",
            "responsibility.added_entries.name",
            "responsibility.added_entries.forename",
            "responsibility.added_entries.dates",
            "responsibility.added_entries.numeration",
            "responsibility.added_entries.titles_associated",
            "responsibility.added_entries.fuller_form",
            "responsibility.added_entries.relator",
            "responsibility.added_entries.subordinate_unit",
            "responsibility.added_entries.location",
            "responsibility.added_entries.date",
        ];
        for p in &paths {
            assert!(resolve_path(p).is_ok(), "path '{}' should resolve", p);
        }
    }

    #[test]
    fn unknown_path_errors() {
        assert!(resolve_path("nonexistent.path").is_err());
        assert!(resolve_path("identification.unknown_field").is_err());
    }

    #[test]
    fn path_kinds_match() {
        use PathKind::*;
        let cases: Vec<(&str, PathKind)> = vec![
            ("identification.record_id", OptionSet),
            ("identification.isbn.value", VecStructCreator),
            ("identification.isbn.qualifying", VecStructField),
            ("coded.languages", VecPush),
            ("coded.country", OptionSet),
            ("description.title.main", OptionInit),
            ("description.title.parallel", VecPush),
            ("description.publication.place", VecStructCreator),
            ("description.physical_description.extent", OptionInit),
            ("notes.items.text", VecStructCreator),
            ("notes.items.note_type", VecStructField),
            ("indexing.subjects.value", VecStructCreator),
            ("local.items.library", VecStructCreator),
            ("international.holding_institutions", VecPush),
        ];
        for (path, expected) in &cases {
            let resolved = resolve_path(path).unwrap();
            assert_eq!(resolved.kind, *expected, "kind mismatch for '{}'", path);
        }
    }

    #[test]
    fn marc_set_and_get_option_string() {
        let mut rec = Record::default();
        let _ = rec.marc_set("identification.record_id", "REC001");
        assert_eq!(rec.marc_get_option("identification.record_id"), Some("REC001".to_string()));
    }

    #[test]
    fn marc_set_local_item_barcode_string() {
        let mut rec = Record::default();
        let _ = rec.marc_set("local.items.library", "MAIN");
        let _ = rec.marc_set("local.items.barcode", "12345");
        assert_eq!(rec.local.items[0].barcode.as_deref(), Some("12345"));
    }

    #[test]
    fn compile_rejects_invalid_subfield_pattern_regex() {
        let j = r#"{"name":"t","blocks":[{"id":"x","fields":[{"tag":"995","subfields":[{"code":"f","target":"local.items.barcode","pattern":"["}]}]}]}"#;
        let cfg: CatalogConfig = serde_json::from_str(j).unwrap();
        assert!(matches!(cfg.compile(), Err(ConfigError::InvalidPattern(_, _))));
    }

    #[test]
    fn record_default_is_valid() {
        let rec = Record::default();
        assert!(rec.valid);
        assert!(rec.validation_issues.is_empty());
    }

    #[test]
    fn marc_set_and_get_vec_string() {
        let mut rec = Record::default();
        let _ = rec.marc_set("identification.national_bibliography_numbers", "NBN1");
        let _ = rec.marc_set("identification.national_bibliography_numbers", "NBN2");
        assert_eq!(rec.marc_get_vec("identification.national_bibliography_numbers"), Some(vec!["NBN1".to_string(), "NBN2".to_string()]));
    }

    #[test]
    fn marc_set_vec_struct_creator_and_field() {
        let mut rec = Record::default();
        let _ = rec.marc_set("identification.isbn.value", "978-0-13-110362-7");
        let _ = rec.marc_set("identification.isbn.qualifying", "hardcover");
        let _ = rec.marc_set("identification.isbn.value", "978-0-13-110363-4");

        assert_eq!(rec.identification.isbn.len(), 2);
        assert_eq!(rec.identification.isbn[0].value, "978-0-13-110362-7");
        assert_eq!(rec.identification.isbn[0].qualifying, Some("hardcover".to_string()));
        assert_eq!(rec.identification.isbn[1].value, "978-0-13-110363-4");
    }

    #[test]
    fn marc_set_option_init() {
        let mut rec = Record::default();
        let _ = rec.marc_set("description.title.main", "Test Title");
        let _ = rec.marc_set("description.title.subtitle", "A Subtitle");

        let title = rec.description.title.as_ref().unwrap();
        assert_eq!(title.main, "Test Title");
        assert_eq!(title.subtitle, Some("A Subtitle".to_string()));
    }

    #[test]
    fn marc_set_vec_push_leaf_value() {
        let mut rec = Record::default();
        let _ = rec.marc_set("coded.languages", "fre");
        let _ = rec.marc_set("coded.languages", "eng");
        assert_eq!(rec.coded.languages.len(), 2);
    }

    #[test]
    fn marc_set_option_leaf_value() {
        let mut rec = Record::default();
        let _ = rec.marc_set("coded.country", "xxu");
        assert!(rec.coded.country.is_some());
    }

    #[test]
    fn marc_set_bare_leaf_value() {
        let mut rec = Record::default();
        let _ = rec.marc_set("indexing.subjects.value", "Mathematics");
        let _ = rec.marc_set("indexing.subjects.heading_type", "topical");
        assert_eq!(rec.indexing.subjects.len(), 1);
        assert_eq!(rec.indexing.subjects[0].value, "Mathematics");
    }

    #[test]
    fn marc_get_vec_through_vec_struct() {
        let mut rec = Record::default();
        let _ = rec.marc_set("notes.items.text", "Note 1");
        let _ = rec.marc_set("notes.items.note_type", "general");
        let _ = rec.marc_set("notes.items.text", "Note 2");

        let texts = rec.marc_get_vec("notes.items.text").unwrap();
        assert_eq!(texts, vec!["Note 1", "Note 2"]);

        let types = rec.marc_get_vec("notes.items.note_type").unwrap();
        assert_eq!(types.len(), 1);
    }

    #[test]
    fn marc_get_option_through_option_struct() {
        let mut rec = Record::default();
        let _ = rec.marc_set("description.physical_description.extent", "300 p.");
        assert_eq!(rec.marc_get_option("description.physical_description.extent"), Some("300 p.".to_string()));
    }

    #[test]
    fn marc_get_vec_through_option_struct() {
        let mut rec = Record::default();
        let _ = rec.marc_set("description.title.parallel", "Titre parallèle");
        let _ = rec.marc_set("description.title.parallel", "Another parallel");
        let v = rec.marc_get_vec("description.title.parallel").unwrap();
        assert_eq!(v, vec!["Titre parallèle", "Another parallel"]);
    }

    #[test]
    fn new_paths_resolve_for_extended_fields() {
        let new_paths = [
            "description.series.title",
            "description.series.volume",
            "description.varying_titles.title",
            "description.frequency",
            "links.records.title",
            "links.records.volume",
            "associated_titles.key_title.main",
            "associated_titles.former_titles.main",
            "associated_titles.variant_titles.main",
            "indexing.uncontrolled_terms",
            "coded.original_languages",
            "international.cataloging_sources.transcribing_agency",
        ];
        for p in &new_paths {
            assert!(resolve_path(p).is_ok(), "new path '{}' should resolve", p);
        }
    }

    #[test]
    fn marc_set_series_statement() {
        let mut rec = Record::default();
        let _ = rec.marc_set("description.series.title", "Collection sciences");
        let _ = rec.marc_set("description.series.volume", "vol. 3");
        let _ = rec.marc_set("description.series.issn", "1234-5678");
        assert_eq!(rec.description.series.len(), 1);
        assert_eq!(rec.description.series[0].title, "Collection sciences");
        assert_eq!(rec.description.series[0].volume, Some("vol. 3".to_string()));
        assert_eq!(rec.description.series[0].issn, Some("1234-5678".to_string()));
    }

    #[test]
    fn marc_set_varying_titles() {
        let mut rec = Record::default();
        let _ = rec.marc_set("description.varying_titles.title", "Alt Title");
        let _ = rec.marc_set("description.varying_titles.remainder", "subtitle");
        let _ = rec.marc_set("description.varying_titles.title", "Another Title");
        assert_eq!(rec.description.varying_titles.len(), 2);
        assert_eq!(rec.description.varying_titles[0].title, "Alt Title");
        assert_eq!(rec.description.varying_titles[0].remainder, Some("subtitle".to_string()));
    }

    #[test]
    fn marc_set_linked_record_with_rich_fields() {
        let mut rec = Record::default();
        let _ = rec.marc_set("links.records.identifier", "REC123");
        let _ = rec.marc_set("links.records.title", "Parent Work");
        let _ = rec.marc_set("links.records.edition", "2nd ed.");
        let _ = rec.marc_set("links.records.issn", "0000-1111");
        let _ = rec.marc_set("links.records.volume", "v. 1");
        assert_eq!(rec.links.records.len(), 1);
        assert_eq!(rec.links.records[0].identifier, "REC123");
        assert_eq!(rec.links.records[0].title, Some("Parent Work".to_string()));
        assert_eq!(rec.links.records[0].edition, Some("2nd ed.".to_string()));
        assert_eq!(rec.links.records[0].issn, Some("0000-1111".to_string()));
        assert_eq!(rec.links.records[0].volume, Some("v. 1".to_string()));
    }

    #[test]
    fn marc_set_associated_titles() {
        let mut rec = Record::default();
        let _ = rec.marc_set("associated_titles.key_title.main", "Key Title");
        let _ = rec.marc_set("associated_titles.key_title.subtitle", "Qualifier");
        assert!(rec.associated_titles.key_title.is_some());
        let kt = rec.associated_titles.key_title.as_ref().unwrap();
        assert_eq!(kt.main, "Key Title");
        assert_eq!(kt.subtitle, Some("Qualifier".to_string()));

        let _ = rec.marc_set("associated_titles.former_titles.main", "Old Title");
        let _ = rec.marc_set("associated_titles.former_titles.main", "Older Title");
        assert_eq!(rec.associated_titles.former_titles.len(), 2);

        let _ = rec.marc_set("associated_titles.variant_titles.main", "Variant");
        assert_eq!(rec.associated_titles.variant_titles.len(), 1);

        let _ = rec.marc_set("associated_titles.abbreviated_title", "Abbrev.");
        assert_eq!(rec.associated_titles.abbreviated_title, Some("Abbrev.".to_string()));
    }

    #[test]
    fn marc_set_uncontrolled_terms() {
        let mut rec = Record::default();
        let _ = rec.marc_set("indexing.uncontrolled_terms", "term1");
        let _ = rec.marc_set("indexing.uncontrolled_terms", "term2");
        assert_eq!(rec.indexing.uncontrolled_terms, vec!["term1", "term2"]);
    }

    #[test]
    fn marc_set_original_languages() {
        let mut rec = Record::default();
        let _ = rec.marc_set("coded.original_languages", "english");
        assert_eq!(rec.coded.original_languages.len(), 1);
    }

    #[test]
    fn marc_set_cataloging_source_extended() {
        let mut rec = Record::default();
        let _ = rec.marc_set("international.cataloging_sources.agency", "DLC");
        let _ = rec.marc_set("international.cataloging_sources.cataloging_language", "eng");
        let _ = rec.marc_set("international.cataloging_sources.transcribing_agency", "DLC");
        let _ = rec.marc_set("international.cataloging_sources.describing_conventions", "rda");
        assert_eq!(rec.international.cataloging_sources.len(), 1);
        assert_eq!(rec.international.cataloging_sources[0].agency, Some("DLC".to_string()));
        assert_eq!(rec.international.cataloging_sources[0].cataloging_language, Some("eng".to_string()));
    }

    #[test]
    fn marc_set_publication_manufacture() {
        let mut rec = Record::default();
        let _ = rec.marc_set("description.publication.place", "New York");
        let _ = rec.marc_set("description.publication.publisher", "Publisher");
        let _ = rec.marc_set("description.publication.date", "2024");
        let _ = rec.marc_set("description.publication.manufacture_place", "Factory City");
        let _ = rec.marc_set("description.publication.manufacturer", "Printer Inc.");
        assert_eq!(rec.description.publication.len(), 1);
        assert_eq!(rec.description.publication[0].manufacture_place, Some("Factory City".to_string()));
    }

    #[test]
    fn marc_set_title_extended_fields() {
        let mut rec = Record::default();
        let _ = rec.marc_set("description.title.main", "Title");
        let _ = rec.marc_set("description.title.medium", "[electronic resource]");
        let _ = rec.marc_set("description.title.number_of_part", "Part 1");
        let _ = rec.marc_set("description.title.name_of_part", "Introduction");
        let t = rec.description.title.as_ref().unwrap();
        assert_eq!(t.medium, Some("[electronic resource]".to_string()));
        assert_eq!(t.number_of_part, Some("Part 1".to_string()));
        assert_eq!(t.name_of_part, Some("Introduction".to_string()));
    }

    #[test]
    fn new_note_types_resolve_via_from_rule_value() {
        let note_types = ["dissertation", "systemDetails", "languageNote", "awards", "reproduction", "frequency", "credits"];
        for nt in &note_types {
            let val = NoteType::from_rule_value(nt);
            assert_ne!(val.to_rule_value(), "", "note type '{}' should round-trip", nt);
        }
    }

    #[test]
    fn new_link_types_resolve_via_from_rule_value() {
        let link_types = [
            "series",
            "supplement",
            "supplementParent",
            "issuedWith",
            "continues",
            "continuedBy",
            "supersedes",
            "supersededBy",
            "translation",
            "translationOf",
            "otherEdition",
            "otherEditionDiffLang",
            "preceding",
            "succeeding",
            "setLevel",
            "subsetLevel",
            "pieceLevel",
        ];
        for lt in &link_types {
            let val = LinkType::from_rule_value(lt);
            assert_eq!(val.to_rule_value(), *lt, "link type '{}' should round-trip", lt);
        }
    }

    #[test]
    fn new_subject_types_resolve_via_from_rule_value() {
        let subject_types = ["personal", "corporate", "meeting", "uniformTitle", "topical", "geographic", "genre", "uncontrolled"];
        for st in &subject_types {
            let val = SubjectType::from_rule_value(st);
            assert_eq!(val.to_rule_value(), *st, "subject type '{}' should round-trip", st);
        }
    }

    #[test]
    fn path_kinds_for_new_fields() {
        use PathKind::*;
        let cases: Vec<(&str, PathKind)> = vec![
            ("description.series.title", VecStructCreator),
            ("description.series.volume", VecStructField),
            ("description.series.issn", VecStructField),
            ("description.varying_titles.title", VecStructCreator),
            ("description.varying_titles.remainder", VecStructField),
            ("description.frequency", OptionSet),
            ("links.records.title", VecStructField),
            ("links.records.volume", VecStructField),
            ("associated_titles.key_title.main", OptionInit),
            ("associated_titles.former_titles.main", VecStructCreator),
            ("associated_titles.variant_titles.main", VecStructCreator),
            ("associated_titles.abbreviated_title", OptionSet),
            ("indexing.uncontrolled_terms", VecPush),
            ("coded.original_languages", VecPush),
        ];
        for (path, expected) in &cases {
            let resolved = resolve_path(path).unwrap();
            assert_eq!(resolved.kind, *expected, "kind mismatch for '{}'", path);
        }
    }
}
