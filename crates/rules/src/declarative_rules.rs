use craft_proof::ProofLang;
use grammarcraft_core::{Confidence, IssueCategory, Replacement, Severity};

use crate::RawFinding;
use crate::case_fold::CaseFolded;
use crate::clarity::{is_portuguese, is_spanish};

/// Clean-room declarative rule specification (`pattern` + positive/negative self-tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclarativeRuleSpec {
    pub id: &'static str,
    pub language: &'static str,
    pub category: IssueCategory,
    pub severity: Severity,
    pub confidence: Confidence,
    pub pattern: &'static str,
    pub replacement: &'static str,
    pub title: &'static str,
    pub explanation: &'static str,
    pub positive_examples: &'static [&'static str],
    pub negative_examples: &'static [&'static str],
}

const BUILTIN_RULES: &[DeclarativeRuleSpec] = &[
    DeclarativeRuleSpec {
        id: "rule.pt.faz_tempo_haver",
        language: "pt",
        category: IssueCategory::SpellingAndGrammar,
        severity: Severity::Warning,
        confidence: Confidence::High,
        pattern: "fazem muitos anos",
        replacement: "faz muitos anos",
        title: "Concordância impessoal",
        explanation: "Com sentido de tempo decorrido, o verbo `fazer` é impessoal (`faz muitos anos`).",
        positive_examples: &["Isso aconteceu fazem muitos anos."],
        negative_examples: &["Isso aconteceu faz muitos anos."],
    },
    DeclarativeRuleSpec {
        id: "rule.pt.meia_cansada",
        language: "pt",
        category: IssueCategory::SpellingAndGrammar,
        severity: Severity::Warning,
        confidence: Confidence::High,
        pattern: "meia cansada",
        replacement: "meio cansada",
        title: "Concordância adverbial",
        explanation: "Como advérbio equivalente a `um pouco`, `meio` fica invariável (`meio cansada`).",
        positive_examples: &["Ela chegou meia cansada hoje."],
        negative_examples: &["Ela chegou meio cansada hoje."],
    },
    DeclarativeRuleSpec {
        id: "rule.en.should_of",
        language: "en",
        category: IssueCategory::SpellingAndGrammar,
        severity: Severity::Warning,
        confidence: Confidence::High,
        pattern: "should of",
        replacement: "should have",
        title: "Grammar",
        explanation: "Use `should have` rather than `should of`.",
        positive_examples: &["We should of checked earlier."],
        negative_examples: &["We should have checked earlier."],
    },
    DeclarativeRuleSpec {
        id: "rule.en.could_of",
        language: "en",
        category: IssueCategory::SpellingAndGrammar,
        severity: Severity::Warning,
        confidence: Confidence::High,
        pattern: "could of",
        replacement: "could have",
        title: "Grammar",
        explanation: "Use `could have` rather than `could of`.",
        positive_examples: &["They could of waited."],
        negative_examples: &["They could have waited."],
    },
    DeclarativeRuleSpec {
        id: "rule.en.would_of",
        language: "en",
        category: IssueCategory::SpellingAndGrammar,
        severity: Severity::Warning,
        confidence: Confidence::High,
        pattern: "would of",
        replacement: "would have",
        title: "Grammar",
        explanation: "Use `would have` rather than `would of`.",
        positive_examples: &["I would of replied sooner."],
        negative_examples: &["I would have replied sooner."],
    },
];

pub fn builtin_rules() -> &'static [DeclarativeRuleSpec] {
    BUILTIN_RULES
}

pub(crate) fn check_paragraph(para_text: &str, lang: ProofLang) -> Vec<RawFinding> {
    let lang_prefix = if is_portuguese(lang) {
        "pt"
    } else if is_spanish(lang) {
        "es"
    } else {
        "en"
    };
    let folded = CaseFolded::new(para_text);

    let mut out = Vec::new();
    for rule in BUILTIN_RULES {
        if rule.language != lang_prefix {
            continue;
        }
        scan_rule(para_text, &folded, rule, &mut out);
    }
    out
}

fn scan_rule(
    para_text: &str,
    folded: &CaseFolded,
    rule: &DeclarativeRuleSpec,
    out: &mut Vec<RawFinding>,
) {
    if rule.pattern.is_empty() {
        // An empty needle matches at every position without advancing the cursor.
        return;
    }
    let lower = folded.as_str();
    let mut cursor = 0usize;
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(rule.pattern)) {
        let start = cursor + rel;
        let end = start + rule.pattern.len();
        let left_ok = lower
            .get(..start)
            .and_then(|s| s.chars().next_back())
            .is_none_or(|c| !c.is_alphanumeric());
        let right_ok = lower
            .get(end..)
            .and_then(|s| s.chars().next())
            .is_none_or(|c| !c.is_alphanumeric());
        if left_ok
            && right_ok
            && let Some((orig_start, orig_end, orig)) = folded.map_slice(para_text, start, end)
        {
            let suggested = match_case(orig, rule.replacement);
            out.push(RawFinding {
                rule_id: rule.id,
                category: rule.category,
                severity: rule.severity,
                confidence: rule.confidence,
                rel_start: orig_start,
                rel_end: orig_end,
                title: rule.title.to_owned(),
                explanation: rule.explanation.to_owned(),
                replacements: vec![Replacement::new(suggested)],
            });
        }
        cursor = end;
    }
}

fn match_case(orig: &str, replacement: &str) -> String {
    let first_upper = orig.chars().next().is_some_and(char::is_uppercase);
    if !first_upper {
        return replacement.to_owned();
    }
    let mut chars = replacement.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = first.to_uppercase().to_string();
    out.push_str(chars.as_str());
    out
}

#[cfg(test)]
pub(crate) fn validate_all_builtin_rule_examples() -> Result<(), String> {
    for rule in BUILTIN_RULES {
        let lang = match rule.language {
            "pt" => crate::proof_adapter::resolve_lang(Some("pt-BR")).0,
            "es" => crate::proof_adapter::resolve_lang(Some("es-ES")).0,
            _ => crate::proof_adapter::resolve_lang(Some("en-US")).0,
        };
        for &pos in rule.positive_examples {
            let hits = check_paragraph(pos, lang);
            if !hits.iter().any(|h| h.rule_id == rule.id) {
                return Err(format!(
                    "rule `{}` failed positive example `{pos}`",
                    rule.id
                ));
            }
        }
        for &neg in rule.negative_examples {
            let hits = check_paragraph(neg, lang);
            if hits.iter().any(|h| h.rule_id == rule.id) {
                return Err(format!(
                    "rule `{}` falsely matched negative example `{neg}`",
                    rule.id
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod empty_pattern_tests {
    use super::*;

    #[test]
    fn empty_pattern_is_skipped_without_looping() {
        let rule = DeclarativeRuleSpec {
            id: "rule.test.empty",
            language: "en",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            pattern: "",
            replacement: "x",
            title: "t",
            explanation: "e",
            positive_examples: &[],
            negative_examples: &[],
        };
        let text = "some text";
        let folded = CaseFolded::new(text);
        let mut out = Vec::new();
        scan_rule(text, &folded, &rule, &mut out);
        assert!(out.is_empty());
    }
}
