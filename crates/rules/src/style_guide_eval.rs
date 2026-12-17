use grammarcraft_core::{
    Confidence, CoreError, CoreResult, IssueCategory, Replacement, Severity, StyleGuide, StyleRule,
    StyleRuleKind,
};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use regex::{Regex, RegexBuilder};

use crate::RawFinding;
use crate::case_fold::CaseFolded;

const MAX_REGEX_SIZE_BYTES: usize = 64 * 1024;
/// Upper bound on distinct compiled patterns kept in the process-wide cache.
const MAX_CACHED_REGEXES: usize = 256;

static REGEX_CACHE: OnceLock<Mutex<HashMap<String, Option<Regex>>>> = OnceLock::new();

/// Validates that any `PatternRule` regex compiles within linear-time bounds.
pub fn validate_style_rule(rule: &StyleRule) -> CoreResult<()> {
    if let StyleRuleKind::PatternRule { pattern, .. } = &rule.kind {
        compile_bounded_regex(pattern)?;
    }
    Ok(())
}

pub(crate) fn check_paragraph(para_text: &str, guide: &StyleGuide) -> Vec<RawFinding> {
    if guide.is_empty() {
        return Vec::new();
    }
    let folded = CaseFolded::new(para_text);
    let mut out = Vec::new();
    for rule in guide.rules() {
        match &rule.kind {
            StyleRuleKind::PreferredTerm {
                discouraged,
                preferred,
                rationale,
            } => eval_preferred_term(
                para_text,
                &folded,
                discouraged,
                preferred,
                rationale,
                &mut out,
            ),
            StyleRuleKind::BrandCasing { exact, rationale } => {
                eval_brand_casing(para_text, &folded, exact, rationale, &mut out);
            }
            StyleRuleKind::PatternRule {
                pattern,
                replacement,
                rationale,
            } => eval_pattern_rule(
                para_text,
                pattern,
                replacement.as_deref(),
                rationale,
                &mut out,
            ),
        }
    }
    out
}

fn eval_preferred_term(
    para_text: &str,
    folded: &CaseFolded,
    discouraged: &str,
    preferred: &str,
    rationale: &str,
    out: &mut Vec<RawFinding>,
) {
    let needle = discouraged.to_lowercase();
    if needle.is_empty() {
        return;
    }
    let lower = folded.as_str();
    let mut cursor = 0usize;
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(&needle)) {
        let start = cursor + rel;
        let end = start + needle.len();
        if word_boundaries(lower, start, end)
            && let Some((orig_start, orig_end, orig)) = folded.map_slice(para_text, start, end)
        {
            let suggested = match_initial_case(orig, preferred);
            out.push(RawFinding {
                rule_id: "style_guide.preferred_term",
                category: IssueCategory::StyleGuide,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: orig_start,
                rel_end: orig_end,
                title: "Preferred term".to_owned(),
                explanation: rationale.to_owned(),
                replacements: vec![Replacement::new(suggested)],
            });
        }
        cursor = end;
    }
}

fn eval_brand_casing(
    para_text: &str,
    folded: &CaseFolded,
    exact: &str,
    rationale: &str,
    out: &mut Vec<RawFinding>,
) {
    let needle = exact.to_lowercase();
    if needle.is_empty() {
        return;
    }
    let lower = folded.as_str();
    let mut cursor = 0usize;
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(&needle)) {
        let start = cursor + rel;
        let end = start + needle.len();
        if word_boundaries(lower, start, end)
            && let Some((orig_start, orig_end, orig)) = folded.map_slice(para_text, start, end)
            && orig != exact
        {
            out.push(RawFinding {
                rule_id: "style_guide.brand_casing",
                category: IssueCategory::StyleGuide,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: orig_start,
                rel_end: orig_end,
                title: "Brand capitalization".to_owned(),
                explanation: rationale.to_owned(),
                replacements: vec![Replacement::new(exact.to_owned())],
            });
        }
        cursor = end;
    }
}

fn eval_pattern_rule(
    para_text: &str,
    pattern: &str,
    replacement: Option<&str>,
    rationale: &str,
    out: &mut Vec<RawFinding>,
) {
    let Some(regex) = cached_regex(pattern) else {
        return;
    };
    for matched in regex.find_iter(para_text) {
        if matched.start() == matched.end() {
            continue;
        }
        let replacements = replacement
            .map(|rep| vec![Replacement::new(rep.to_owned())])
            .unwrap_or_default();
        out.push(RawFinding {
            rule_id: "style_guide.pattern",
            category: IssueCategory::StyleGuide,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: matched.start(),
            rel_end: matched.end(),
            title: "Style rule".to_owned(),
            explanation: rationale.to_owned(),
            replacements,
        });
    }
}

/// Returns the compiled regex for `pattern` (`None` when it is invalid), memoised in a bounded
/// process-wide cache so per-sentence evaluation does not recompile the same pattern.
fn cached_regex(pattern: &str) -> Option<Regex> {
    let cache = REGEX_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.get(pattern) {
            return hit.clone();
        }
    }
    let compiled = compile_bounded_regex(pattern).ok();
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= MAX_CACHED_REGEXES {
        guard.clear();
    }
    guard.insert(pattern.to_owned(), compiled.clone());
    compiled
}

fn compile_bounded_regex(pattern: &str) -> CoreResult<Regex> {
    RegexBuilder::new(pattern)
        .size_limit(MAX_REGEX_SIZE_BYTES)
        .dfa_size_limit(MAX_REGEX_SIZE_BYTES)
        .build()
        .map_err(|err| CoreError::InvalidStyleRule(format!("invalid regex `{pattern}`: {err}")))
}

fn word_boundaries(text: &str, start: usize, end: usize) -> bool {
    let left_ok = text
        .get(..start)
        .and_then(|s| s.chars().next_back())
        .is_none_or(|c| !c.is_alphanumeric());
    let right_ok = text
        .get(end..)
        .and_then(|s| s.chars().next())
        .is_none_or(|c| !c.is_alphanumeric());
    left_ok && right_ok
}

fn match_initial_case(original: &str, replacement: &str) -> String {
    if original.chars().next().is_some_and(char::is_uppercase) {
        let mut chars = replacement.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => String::new(),
        }
    } else {
        replacement.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(pattern: &str, text: &str) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        eval_pattern_rule(text, pattern, Some("x"), "why", &mut out);
        out.iter().map(|f| (f.rel_start, f.rel_end)).collect()
    }

    #[test]
    fn regex_cache_does_not_change_results() {
        let pattern = r"\bfoo\d+\b";
        let text = "foo1 bar foo22 baz";
        let uncached: Vec<_> = compile_bounded_regex(pattern)
            .map(|re| re.find_iter(text).map(|m| (m.start(), m.end())).collect())
            .unwrap_or_default();
        let first = run(pattern, text);
        let second = run(pattern, text);
        assert_eq!(first, uncached);
        assert_eq!(first, second);
        assert_eq!(first.len(), 2);
    }

    #[test]
    fn invalid_pattern_stays_silent_when_cached() {
        assert!(run("(unclosed", "text (unclosed").is_empty());
        assert!(run("(unclosed", "text (unclosed").is_empty());
    }

    #[test]
    fn cache_is_bounded() {
        for i in 0..(MAX_CACHED_REGEXES + 10) {
            let _ = run(&format!("pat{i}"), "pat1");
        }
        let len = REGEX_CACHE
            .get()
            .map(|c| c.lock().unwrap_or_else(|e| e.into_inner()).len())
            .unwrap_or(0);
        assert!(len <= MAX_CACHED_REGEXES);
    }
}
