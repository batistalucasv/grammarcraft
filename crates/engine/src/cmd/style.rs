//! Custom dictionary, style guide, snippets, similarity, and citations command handlers.

use std::collections::BTreeMap;
use std::sync::Arc;

use grammarcraft_core::{
    CitationStyle, PersonalDictionary, SnippetCatalog, StyleGuide, StyleRule, StyleRuleKind,
    format_bibliography, parse_bibtex_entries, validate_citations,
};
use grammarcraft_rules::{check_local_similarity, validate_style_rule};
use serde_json::{Value, json};

use super::p;
use crate::{CmdError, CmdResult, Session, io};

pub(super) fn dict_add(session: &mut Session, params: &Value) -> CmdResult {
    let word = p::req_str(params, "word")?;
    let case_sensitive = p::opt_bool(params, "case_sensitive")?.unwrap_or(false);
    let mut candidate = PersonalDictionary::clone(&session.personal_dict);
    let added = candidate.add_with_case(word, case_sensitive)?;
    let mut next = session.snapshot();
    next.personal_dict = Arc::new(candidate);
    session.commit(next);
    Ok(json!({
        "word": word.trim(),
        "case_sensitive": case_sensitive,
        "added": added,
        "count": session.personal_dict.len(),
    }))
}

pub(super) fn dict_remove(session: &mut Session, params: &Value) -> CmdResult {
    let word = p::req_str(params, "word")?;
    let mut candidate = PersonalDictionary::clone(&session.personal_dict);
    let removed = candidate.remove(word)?;
    let mut next = session.snapshot();
    next.personal_dict = Arc::new(candidate);
    session.commit(next);
    Ok(json!({
        "word": word.trim(),
        "removed": removed,
        "count": session.personal_dict.len(),
    }))
}

pub(super) fn dict_import(session: &mut Session, params: &Value) -> CmdResult {
    let path = p::req_str(params, "path")?;
    let imported = io::import_custom_dictionary(path)?;
    let mut candidate = PersonalDictionary::clone(&session.personal_dict);
    let added = candidate.merge(&imported)?;
    let mut next = session.snapshot();
    next.personal_dict = Arc::new(candidate);
    session.commit(next);
    Ok(json!({
        "path": path,
        "imported": imported.len(),
        "added": added,
        "count": session.personal_dict.len(),
    }))
}

pub(super) fn dict_export(session: &mut Session, params: &Value) -> CmdResult {
    let path = p::req_str(params, "path")?;
    let encoding = p::opt_str(params, "encoding")?.unwrap_or("utf8");
    let utf16le = match encoding {
        "utf8" | "utf-8" => false,
        "utf16le" | "utf-16le" => true,
        other => {
            return Err(CmdError::Params(format!(
                "unsupported `encoding` `{other}` (expected `utf8` or `utf16le`)"
            )));
        }
    };
    let bytes = io::export_custom_dictionary(path, &session.personal_dict, utf16le)?;
    Ok(json!({
        "path": path,
        "encoding": if utf16le { "utf16le" } else { "utf8" },
        "bytes": bytes,
        "count": session.personal_dict.len(),
    }))
}

pub(super) fn style_add_rule(session: &mut Session, params: &Value) -> CmdResult {
    let id = p::req_str(params, "id")?;
    let kind_tag = p::req_str(params, "kind")?;
    let kind = parse_style_kind(kind_tag, params)?;
    let rule = StyleRule::new(id, kind)?;
    validate_style_rule(&rule)?;

    let mut candidate = StyleGuide::clone(&session.style_guide);
    let added = candidate.add_rule(rule)?;
    let mut next = session.snapshot();
    next.style_guide = Arc::new(candidate);
    session.commit(next);
    Ok(json!({
        "id": id.trim(),
        "added": added,
        "count": session.style_guide.len(),
    }))
}

fn parse_style_kind(kind_tag: &str, params: &Value) -> Result<StyleRuleKind, CmdError> {
    match kind_tag {
        "preferred_term" => Ok(StyleRuleKind::PreferredTerm {
            discouraged: p::req_str(params, "discouraged")?.to_owned(),
            preferred: p::req_str(params, "preferred")?.to_owned(),
            rationale: p::req_str(params, "rationale")?.to_owned(),
        }),
        "brand_casing" => Ok(StyleRuleKind::BrandCasing {
            exact: p::req_str(params, "exact")?.to_owned(),
            rationale: p::req_str(params, "rationale")?.to_owned(),
        }),
        "pattern" => Ok(StyleRuleKind::PatternRule {
            pattern: p::req_str(params, "pattern")?.to_owned(),
            replacement: p::opt_str(params, "replacement")?.map(ToOwned::to_owned),
            rationale: p::req_str(params, "rationale")?.to_owned(),
        }),
        other => Err(CmdError::Params(format!(
            "unsupported `kind` `{other}` (expected `preferred_term`, `brand_casing`, or `pattern`)"
        ))),
    }
}

pub(super) fn style_remove_rule(session: &mut Session, params: &Value) -> CmdResult {
    let id = p::req_str(params, "id")?;
    let mut candidate = StyleGuide::clone(&session.style_guide);
    let removed = candidate.remove_rule(id)?;
    let mut next = session.snapshot();
    next.style_guide = Arc::new(candidate);
    session.commit(next);
    Ok(json!({
        "id": id.trim(),
        "removed": removed,
        "count": session.style_guide.len(),
    }))
}

pub(super) fn style_list(session: &mut Session, _params: &Value) -> CmdResult {
    let rules = serde_json::to_value(session.style_guide().rules())
        .map_err(|e| CmdError::Failed(format!("failed to serialize style rules: {e}")))?;
    Ok(json!({
        "rules": rules,
        "count": session.style_guide().len(),
    }))
}

pub(super) fn style_export(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let path = p::opt_str(params, "path")?;
    let count = session.style_guide().len();
    match path {
        Some(path) => {
            let (json_text, bytes) = io::export_style_guide_file(path, session.style_guide())?;
            Ok(json!({
                "path": path,
                "bytes": bytes,
                "count": count,
                "json": json_text,
            }))
        }
        None => {
            let json_text = io::serialize_style_guide_json(session.style_guide())?;
            let bytes = json_text.len();
            Ok(json!({
                "bytes": bytes,
                "count": count,
                "json": json_text,
            }))
        }
    }
}

pub(super) fn style_import(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let path = p::opt_str(params, "path")?;
    let raw_json = p::opt_str(params, "json")?;
    let (imported, source, imported_path) = match (path, raw_json) {
        (Some(path), None) => (io::import_style_guide_file(path)?, "path", Some(path)),
        (None, Some(raw)) => (io::parse_style_guide_json(raw)?, "json", None),
        (Some(_), Some(_)) => {
            return Err(CmdError::Params(
                "provide either `path` or `json`, not both".to_owned(),
            ));
        }
        (None, None) => {
            return Err(CmdError::Params(
                "either `path` or `json` is required".to_owned(),
            ));
        }
    };
    let imported_count = imported.len();
    let mut next = session.snapshot();
    next.style_guide = Arc::new(imported);
    session.commit(next);

    let mut result = json!({
        "imported": imported_count,
        "count": session.style_guide.len(),
        "source": source,
    });
    if let Some(p) = imported_path
        && let Some(obj) = result.as_object_mut()
    {
        obj.insert("path".to_owned(), Value::String(p.to_owned()));
    }
    Ok(result)
}

pub(super) fn style_preset(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let raw_preset = p::req_str(params, "preset")?;
    let (preset_name, guide) = build_preset_style_guide(raw_preset)?;
    let mut next = session.snapshot();
    next.style_guide = Arc::new(guide);
    session.commit(next);
    let rules = serde_json::to_value(session.style_guide.rules())
        .map_err(|e| CmdError::Failed(format!("failed to serialize style rules: {e}")))?;
    Ok(json!({
        "preset": preset_name,
        "count": session.style_guide.len(),
        "rules": rules,
    }))
}

#[derive(Clone, Copy)]
enum PresetRuleSpec {
    Preferred {
        id: &'static str,
        discouraged: &'static str,
        preferred: &'static str,
        rationale: &'static str,
    },
    Brand {
        id: &'static str,
        exact: &'static str,
        rationale: &'static str,
    },
}

const ACADEMIC_PRESET_RULES: &[PresetRuleSpec] = &[
    PresetRuleSpec::Preferred {
        id: "academic-no-contraction-dont",
        discouraged: "don't",
        preferred: "do not",
        rationale: "Academic style prefers uncontracted verb forms.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-no-contraction-cant",
        discouraged: "can't",
        preferred: "cannot",
        rationale: "Academic style prefers uncontracted verb forms.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-no-contraction-wont",
        discouraged: "won't",
        preferred: "will not",
        rationale: "Academic style prefers uncontracted verb forms.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-prefer-numerous",
        discouraged: "a lot of",
        preferred: "numerous",
        rationale: "Use precise academic quantifiers instead of informal phrasing.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-prefer-demonstrates",
        discouraged: "shows that",
        preferred: "demonstrates that",
        rationale: "Use formal scholarly verbs when presenting evidence.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-prefer-children",
        discouraged: "kids",
        preferred: "children",
        rationale: "Prefer formal terminology in academic writing.",
    },
];

const TECHNICAL_PRESET_RULES: &[PresetRuleSpec] = &[
    PresetRuleSpec::Preferred {
        id: "tech-prefer-use",
        discouraged: "utilize",
        preferred: "use",
        rationale: "Technical documentation prefers plain, direct verbs.",
    },
    PresetRuleSpec::Preferred {
        id: "tech-prefer-before",
        discouraged: "prior to",
        preferred: "before",
        rationale: "Prefer simple prepositions in technical instructions.",
    },
    PresetRuleSpec::Preferred {
        id: "tech-prefer-to",
        discouraged: "in order to",
        preferred: "to",
        rationale: "Keep procedural steps concise.",
    },
    PresetRuleSpec::Brand {
        id: "tech-casing-json",
        exact: "JSON",
        rationale: "Use uppercase for the JSON format acronym.",
    },
    PresetRuleSpec::Brand {
        id: "tech-casing-api",
        exact: "API",
        rationale: "Use uppercase for the API acronym.",
    },
    PresetRuleSpec::Brand {
        id: "tech-casing-http",
        exact: "HTTP",
        rationale: "Use uppercase for the HTTP protocol acronym.",
    },
];

const MARKETING_PRESET_RULES: &[PresetRuleSpec] = &[
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-help",
        discouraged: "assist",
        preferred: "help",
        rationale: "Use warm, customer-friendly verbs in marketing copy.",
    },
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-buy",
        discouraged: "purchase",
        preferred: "buy",
        rationale: "Prefer conversational action verbs for readers.",
    },
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-get",
        discouraged: "obtain",
        preferred: "get",
        rationale: "Keep calls to action direct and approachable.",
    },
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-start",
        discouraged: "commence",
        preferred: "start",
        rationale: "Use energetic, everyday language.",
    },
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-free",
        discouraged: "complimentary",
        preferred: "free",
        rationale: "Communicate value clearly without formal jargon.",
    },
];

const CONCISE_PRESET_RULES: &[PresetRuleSpec] = &[
    PresetRuleSpec::Preferred {
        id: "concise-because",
        discouraged: "due to the fact that",
        preferred: "because",
        rationale: "Replace wordy connective phrases with a single word.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-if",
        discouraged: "in the event that",
        preferred: "if",
        rationale: "Replace conditional filler with `if`.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-now",
        discouraged: "at this point in time",
        preferred: "now",
        rationale: "Replace temporal filler with `now`.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-about",
        discouraged: "with regard to",
        preferred: "about",
        rationale: "Use direct prepositions.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-can",
        discouraged: "has the ability to",
        preferred: "can",
        rationale: "Use active modal verbs instead of noun phrases.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-to",
        discouraged: "in order to",
        preferred: "to",
        rationale: "Remove redundant infinitive lead-ins.",
    },
];

fn build_preset_style_guide(raw_preset: &str) -> Result<(&'static str, StyleGuide), CmdError> {
    let canonical = raw_preset.trim().to_ascii_lowercase();
    let (name, specs): (&'static str, &[PresetRuleSpec]) = match canonical.as_str() {
        "academic" => ("academic", ACADEMIC_PRESET_RULES),
        "technical" => ("technical", TECHNICAL_PRESET_RULES),
        "marketing" => ("marketing", MARKETING_PRESET_RULES),
        "concise" => ("concise", CONCISE_PRESET_RULES),
        _ => {
            return Err(CmdError::Params(format!(
                "unsupported `preset` `{}` (expected `academic`, `technical`, `marketing`, or `concise`)",
                raw_preset.trim()
            )));
        }
    };

    let mut guide = StyleGuide::new();
    for spec in specs {
        let (id, kind) = match *spec {
            PresetRuleSpec::Preferred {
                id,
                discouraged,
                preferred,
                rationale,
            } => (
                id,
                StyleRuleKind::PreferredTerm {
                    discouraged: discouraged.to_owned(),
                    preferred: preferred.to_owned(),
                    rationale: rationale.to_owned(),
                },
            ),
            PresetRuleSpec::Brand {
                id,
                exact,
                rationale,
            } => (
                id,
                StyleRuleKind::BrandCasing {
                    exact: exact.to_owned(),
                    rationale: rationale.to_owned(),
                },
            ),
        };
        let rule = StyleRule::new(id, kind)?;
        validate_style_rule(&rule)?;
        let _ = guide.add_rule(rule)?;
    }
    Ok((name, guide))
}

pub(super) fn snippet_add(session: &mut Session, params: &Value) -> CmdResult {
    let prefix = p::req_str(params, "prefix")?;
    let title = p::req_str(params, "title")?;
    let body = p::req_str(params, "body")?;
    let mut candidate = SnippetCatalog::clone(&session.snippets);
    let added = candidate.add(prefix, title, body)?;
    let mut next = session.snapshot();
    next.snippets = Arc::new(candidate);
    session.commit(next);
    Ok(json!({
        "prefix": prefix.trim().to_ascii_lowercase(),
        "added": added,
        "count": session.snippets.len(),
    }))
}

pub(super) fn snippet_remove(session: &mut Session, params: &Value) -> CmdResult {
    let prefix = p::req_str(params, "prefix")?;
    let mut candidate = SnippetCatalog::clone(&session.snippets);
    let removed = candidate.remove(prefix)?;
    let mut next = session.snapshot();
    next.snippets = Arc::new(candidate);
    session.commit(next);
    Ok(json!({
        "prefix": prefix.trim().to_ascii_lowercase(),
        "removed": removed,
        "count": session.snippets.len(),
    }))
}

pub(super) fn snippet_expand(session: &mut Session, params: &Value) -> CmdResult {
    let prefix = p::req_str(params, "prefix")?;
    let values = parse_string_map(params, "values")?;
    let expanded = session.snippets().expand(prefix, &values)?;
    Ok(json!({
        "prefix": prefix.trim().to_ascii_lowercase(),
        "text": expanded,
    }))
}

fn parse_string_map(params: &Value, key: &str) -> Result<BTreeMap<String, String>, CmdError> {
    let Some(raw) = params.get(key) else {
        return Ok(BTreeMap::new());
    };
    if raw.is_null() {
        return Ok(BTreeMap::new());
    }
    let Some(obj) = raw.as_object() else {
        return Err(CmdError::Params(format!(
            "`{key}` must be a JSON object mapping placeholder names to strings"
        )));
    };
    let mut map = BTreeMap::new();
    for (k, v) in obj {
        let Some(val_str) = v.as_str() else {
            return Err(CmdError::Params(format!("`{key}.{k}` must be a string")));
        };
        map.insert(k.clone(), val_str.to_owned());
    }
    Ok(map)
}

pub(super) fn snippet_list(session: &mut Session, _params: &Value) -> CmdResult {
    let snippets = serde_json::to_value(session.snippets().list())
        .map_err(|e| CmdError::Failed(format!("failed to serialize snippets: {e}")))?;
    Ok(json!({
        "snippets": snippets,
        "count": session.snippets().len(),
    }))
}

pub(super) fn similarity_check(session: &mut Session, params: &Value) -> CmdResult {
    let directory = p::req_str(params, "directory")?;
    let corpus = io::load_local_corpus(directory)?;
    let report = check_local_similarity(session.doc.text(), &corpus)?;
    session.last_similarity = Some(report.clone());
    serde_json::to_value(&report)
        .map_err(|e| CmdError::Failed(format!("failed to serialize similarity report: {e}")))
}

pub(super) fn citations_validate(session: &mut Session, params: &Value) -> CmdResult {
    let bibtex = p::req_str(params, "bibtex")?;
    let entries = parse_bibtex_entries(bibtex)?;
    let diagnostics = validate_citations(&entries);
    session.last_citation_issues = diagnostics.clone();
    Ok(json!({
        "entry_count": entries.len(),
        "issues": diagnostics,
    }))
}

pub(super) fn citations_format(session: &mut Session, params: &Value) -> CmdResult {
    let bibtex = p::req_str(params, "bibtex")?;
    let style_raw = p::req_str(params, "style")?;
    let style = CitationStyle::parse(style_raw)?;
    let entries = parse_bibtex_entries(bibtex)?;
    let diagnostics = validate_citations(&entries);
    let formatted = format_bibliography(&entries, style);
    session.last_citation_issues = diagnostics.clone();
    session.last_citations = formatted.clone();
    Ok(json!({
        "style": style.as_str(),
        "formatted": formatted,
        "issues": diagnostics,
    }))
}
