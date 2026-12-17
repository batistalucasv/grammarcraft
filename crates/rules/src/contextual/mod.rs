mod en;
mod es;
mod pt_br;

use std::sync::OnceLock;

use aho_corasick::AhoCorasick;
use craft_proof::ProofLang;
use grammarcraft_core::{Confidence, IssueCategory, Replacement, Severity};

use self::en::{EN_GUARDED_PATTERNS, EN_PATTERNS};
use self::es::{ES_GUARDED_PATTERNS, ES_PATTERNS};
use self::pt_br::{PT_GUARDED_PATTERNS, PT_PATTERNS};
use crate::RawFinding;
use crate::case_fold::CaseFolded;
use crate::clarity::{is_portuguese, is_spanish};
use crate::data::parse_rows;

pub(super) struct ContextualPattern {
    pub(super) needle: &'static str,
    pub(super) target_sub: &'static str,
    pub(super) replacement: &'static str,
    pub(super) title: &'static str,
    pub(super) explanation: &'static str,
}

/// Builds patterns from five-column TSV rows
/// (`needle`, `target_sub`, `replacement`, `title`, `explanation`).
fn parse_patterns(src: &'static str) -> Vec<ContextualPattern> {
    parse_rows::<5>(src)
        .0
        .into_iter()
        .map(
            |[needle, target_sub, replacement, title, explanation]| ContextualPattern {
                needle,
                target_sub,
                replacement,
                title,
                explanation,
            },
        )
        .collect()
}

pub(super) struct GuardedPattern {
    pub(super) pattern: ContextualPattern,
    pub(super) blocked_if_preceded_by: &'static [&'static str],
    pub(super) blocked_if_followed_by: &'static [&'static str],
}

struct LanguageTable {
    patterns: &'static [ContextualPattern],
    guarded: &'static [GuardedPattern],
    automaton: &'static OnceLock<Option<AhoCorasick>>,
}

struct ResolvedPattern<'a> {
    pattern: &'a ContextualPattern,
    blocked_if_preceded_by: &'a [&'static str],
    blocked_if_followed_by: &'a [&'static str],
}

static EN_AUTOMATON: OnceLock<Option<AhoCorasick>> = OnceLock::new();
static PT_AUTOMATON: OnceLock<Option<AhoCorasick>> = OnceLock::new();
static ES_AUTOMATON: OnceLock<Option<AhoCorasick>> = OnceLock::new();

const PT_TIME_UNITS: &[&str] = &[
    "anos", "ano", "meses", "mês", "dias", "dia", "semanas", "semana", "horas", "hora", "minutos",
    "minuto", "décadas", "década", "séculos", "século",
];

const PT_COUNT_WORDS: &[&str] = &[
    "um", "uma", "dois", "duas", "três", "quatro", "cinco", "seis", "sete", "oito", "nove", "dez",
    "muitos", "muitas", "vários", "várias", "alguns", "algumas", "poucos", "poucas", "tantos",
    "tantas", "quantos", "quantas",
];

const PT_A_TIME_PREV_BLOCKERS: &[&str] = &[
    "daqui",
    "hoje",
    "amanhã",
    "agora",
    "de",
    "entre",
    "desde",
    "até",
    "inferior",
    "superior",
    "igual",
    "equivalente",
    "condenado",
    "condenada",
    "condenados",
    "condenadas",
    "sentenciado",
    "sentenciada",
    "limitado",
    "limitada",
    "reduzido",
    "reduzida",
    "próximo",
    "próxima",
    "chega",
    "chegar",
    "chegando",
    "chegou",
    "chegaram",
    "atingiu",
    "alcançou",
    "somou",
    "totalizou",
    "dura",
    "duram",
    "durou",
    "vai",
    "leva",
    "levou",
    "levará",
    "demora",
    "demorou",
    "volta",
    "voltou",
    "subiu",
    "caiu",
    "passou",
    "reduziu",
    "aumentou",
    "ampliou",
    "estendeu",
];

const PT_A_TIME_NEXT_BLOCKERS: &[&str] = &["de", "do", "da", "dos", "das", "para", "ou", "a", "e"];

fn build_automaton(
    patterns: &[ContextualPattern],
    guarded: &[GuardedPattern],
) -> Option<AhoCorasick> {
    let needles = patterns
        .iter()
        .map(|p| p.needle)
        .chain(guarded.iter().map(|g| g.pattern.needle));
    AhoCorasick::new(needles).ok()
}

fn language_table(lang: ProofLang) -> Option<LanguageTable> {
    if is_portuguese(lang) {
        Some(LanguageTable {
            patterns: PT_PATTERNS.as_slice(),
            guarded: PT_GUARDED_PATTERNS,
            automaton: &PT_AUTOMATON,
        })
    } else if is_spanish(lang) {
        Some(LanguageTable {
            patterns: ES_PATTERNS.as_slice(),
            guarded: ES_GUARDED_PATTERNS,
            automaton: &ES_AUTOMATON,
        })
    } else if lang.is_english() {
        Some(LanguageTable {
            patterns: EN_PATTERNS.as_slice(),
            guarded: EN_GUARDED_PATTERNS,
            automaton: &EN_AUTOMATON,
        })
    } else {
        None
    }
}

fn resolve_pattern<'a>(
    patterns: &'a [ContextualPattern],
    guarded: &'a [GuardedPattern],
    pat_id: usize,
) -> Option<ResolvedPattern<'a>> {
    if let Some(pattern) = patterns.get(pat_id) {
        return Some(ResolvedPattern {
            pattern,
            blocked_if_preceded_by: &[],
            blocked_if_followed_by: &[],
        });
    }
    let item = guarded.get(pat_id.checked_sub(patterns.len())?)?;
    Some(ResolvedPattern {
        pattern: &item.pattern,
        blocked_if_preceded_by: item.blocked_if_preceded_by,
        blocked_if_followed_by: item.blocked_if_followed_by,
    })
}

pub(crate) fn check_paragraph(para_text: &str, lang: ProofLang) -> Vec<RawFinding> {
    let Some(table) = language_table(lang) else {
        return Vec::new();
    };
    let folded = CaseFolded::new(para_text);
    let mut out = Vec::new();
    scan_indexed(para_text, &folded, &table, &mut out);
    if is_portuguese(lang) {
        check_pt_end_of_question(para_text, &folded, &mut out);
        check_pt_elapsed_time_a(para_text, &folded, &mut out);
    }
    out
}

fn scan_indexed(
    para_text: &str,
    folded: &CaseFolded,
    table: &LanguageTable,
    out: &mut Vec<RawFinding>,
) {
    let Some(ac) = table
        .automaton
        .get_or_init(|| build_automaton(table.patterns, table.guarded))
        .as_ref()
    else {
        return;
    };
    let lower = folded.as_str();
    let Ok(matches) = ac.try_find_overlapping_iter(lower) else {
        return;
    };
    let mut hits: Vec<(usize, usize, usize)> = matches
        .map(|m| (m.pattern().as_usize(), m.start(), m.end()))
        .collect();
    if hits.is_empty() {
        return;
    }
    // Preserve exact pattern-table priority and left-to-right scan order so
    // deduplication and finding order match the original per-pattern scan.
    hits.sort_unstable_by_key(|&(pat_id, start, _)| (pat_id, start));

    let mut prev_pat: Option<(usize, usize)> = None;
    for (pat_id, start, end) in hits {
        if let Some((last_id, last_end)) = prev_pat
            && last_id == pat_id
            && start < last_end
        {
            continue;
        }
        prev_pat = Some((pat_id, end));
        let Some(resolved) = resolve_pattern(table.patterns, table.guarded, pat_id) else {
            continue;
        };
        emit_pattern_match(para_text, folded, resolved, (start, end), out);
    }
}

fn emit_pattern_match(
    para_text: &str,
    folded: &CaseFolded,
    resolved: ResolvedPattern<'_>,
    span: (usize, usize),
    out: &mut Vec<RawFinding>,
) {
    let (start, end) = span;
    let lower = folded.as_str();
    let pattern = resolved.pattern;
    if !needle_boundaries_ok(lower, pattern.needle, start, end)
        || is_blocked_by_context(
            lower,
            start,
            end,
            resolved.blocked_if_preceded_by,
            resolved.blocked_if_followed_by,
        )
    {
        return;
    }
    let Some(sub_rel) = find_target_sub(pattern.needle, pattern.target_sub) else {
        return;
    };
    let target_start = start + sub_rel;
    let target_end = target_start + pattern.target_sub.len();
    if let Some((orig_start, orig_end, orig)) =
        folded.map_slice(para_text, target_start, target_end)
        && !out.iter().any(|existing| {
            existing.rule_id == "contextual.confusable"
                && existing.rel_start == orig_start
                && existing.rel_end == orig_end
        })
    {
        let replacement = match_case(orig, pattern.replacement);
        out.push(RawFinding {
            rule_id: "contextual.confusable",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: orig_start,
            rel_end: orig_end,
            title: pattern.title.to_owned(),
            explanation: pattern.explanation.to_owned(),
            replacements: vec![Replacement::new(replacement)],
        });
    }
}

fn check_pt_end_of_question(para_text: &str, folded: &CaseFolded, out: &mut Vec<RawFinding>) {
    let lower = folded.as_str();
    for (needle, target_sub) in [("porque?", "porque"), ("por que?", "por que")] {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(needle)) {
            let start = cursor + rel;
            let target_end = start + target_sub.len();
            if left_boundary(lower, start)
                && let Some((orig_start, orig_end, orig)) =
                    folded.map_slice(para_text, start, target_end)
            {
                let replacement = match_case(orig, "por quê");
                out.push(RawFinding {
                    rule_id: "contextual.por_que",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: orig_start,
                    rel_end: orig_end,
                    title: "Uso de por quê".to_owned(),
                    explanation: "Em fim de frase antes de ponto de interrogação, use `por quê`."
                        .to_owned(),
                    replacements: vec![Replacement::new(replacement)],
                });
            }
            cursor = start + needle.len();
        }
    }
}

struct SpaceToken<'a> {
    start: usize,
    end: usize,
    word: &'a str,
    ends_clause: bool,
}

fn check_pt_elapsed_time_a(para_text: &str, folded: &CaseFolded, out: &mut Vec<RawFinding>) {
    let tokens = space_tokens(folded.as_str());
    for (idx, t0) in tokens.iter().enumerate() {
        if t0.word != "a" || t0.ends_clause {
            continue;
        }
        let Some(t1) = tokens.get(idx + 1) else {
            continue;
        };
        let Some(t2) = tokens.get(idx + 2) else {
            continue;
        };
        if t1.ends_clause || !is_pt_count(t1.word) || !PT_TIME_UNITS.contains(&t2.word) {
            continue;
        }
        let next_opt = (!t2.ends_clause).then(|| tokens.get(idx + 3)).flatten();
        let has_atras = next_opt.is_some_and(|t3| t3.word == "atrás");
        if !has_atras && is_pt_time_a_blocked(&tokens, idx, next_opt) {
            continue;
        }
        if let Some((orig_start, orig_end, orig)) = folded.map_slice(para_text, t0.start, t0.end) {
            out.push(RawFinding {
                rule_id: "contextual.confusable",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: orig_start,
                rel_end: orig_end,
                title: "Confusão a/há".to_owned(),
                explanation: "Use o verbo `há` para indicar tempo decorrido.".to_owned(),
                replacements: vec![Replacement::new(match_case(orig, "há"))],
            });
        }
    }
}

fn is_pt_time_a_blocked(
    tokens: &[SpaceToken<'_>],
    idx: usize,
    next_opt: Option<&SpaceToken<'_>>,
) -> bool {
    let prev_blocks = idx
        .checked_sub(1)
        .and_then(|i| tokens.get(i))
        .filter(|prev| !prev.ends_clause)
        .is_some_and(|prev| is_pt_count(prev.word) || PT_A_TIME_PREV_BLOCKERS.contains(&prev.word));
    let next_blocks = next_opt.is_some_and(|next| PT_A_TIME_NEXT_BLOCKERS.contains(&next.word));
    prev_blocks || next_blocks
}

fn is_pt_count(word: &str) -> bool {
    (!word.is_empty() && word.chars().all(|c| c.is_ascii_digit())) || PT_COUNT_WORDS.contains(&word)
}

fn space_tokens(text: &str) -> Vec<SpaceToken<'_>> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(s) = start.take() {
                push_space_token(text, s, idx, &mut tokens);
            }
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start {
        push_space_token(text, s, text.len(), &mut tokens);
    }
    tokens
}

fn push_space_token<'a>(
    text: &'a str,
    raw_start: usize,
    raw_end: usize,
    out: &mut Vec<SpaceToken<'a>>,
) {
    let Some(raw) = text.get(raw_start..raw_end) else {
        return;
    };
    let after_lead = raw.trim_start_matches(['(', '[', '"', '\'', '“', '‘', '«']);
    let lead_bytes = raw.len() - after_lead.len();
    let word = after_lead.trim_end_matches([
        '.', ',', ';', ':', '!', '?', ')', ']', '"', '\'', '”', '’', '»', '…',
    ]);
    if word.is_empty() {
        return;
    }
    let trailing = after_lead.get(word.len()..).unwrap_or("");
    let ends_clause = trailing
        .chars()
        .any(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '…'));
    let start = raw_start + lead_bytes;
    let end = start + word.len();
    out.push(SpaceToken {
        start,
        end,
        word,
        ends_clause,
    });
}

fn find_target_sub(needle: &str, target_sub: &str) -> Option<usize> {
    let mut cursor = 0usize;
    while let Some(rel) = needle.get(cursor..).and_then(|s| s.find(target_sub)) {
        let start = cursor + rel;
        let end = start + target_sub.len();
        if has_word_boundaries(needle, start, end) {
            return Some(start);
        }
        cursor = start + target_sub.chars().next().map_or(1, char::len_utf8);
    }
    None
}

fn is_blocked_by_context(
    lower: &str,
    start: usize,
    end: usize,
    blocked_if_preceded_by: &[&str],
    blocked_if_followed_by: &[&str],
) -> bool {
    if !blocked_if_preceded_by.is_empty()
        && let Some(prev) = prev_word(lower, start)
        && blocked_if_preceded_by.contains(&prev)
    {
        return true;
    }
    if !blocked_if_followed_by.is_empty()
        && let Some(next) = next_word(lower, end)
        && blocked_if_followed_by.contains(&next)
    {
        return true;
    }
    false
}

fn prev_word(text: &str, start: usize) -> Option<&str> {
    let before = text.get(..start)?.trim_end();
    let word_start = before
        .char_indices()
        .rev()
        .find(|(_, c)| !c.is_alphanumeric() && *c != '-' && *c != '\'')
        .map_or(0, |(idx, ch)| idx + ch.len_utf8());
    before.get(word_start..).filter(|w| !w.is_empty())
}

fn next_word(text: &str, end: usize) -> Option<&str> {
    let after = text.get(end..)?.trim_start();
    let word_end = after
        .char_indices()
        .find(|(_, c)| !c.is_alphanumeric() && *c != '-' && *c != '\'')
        .map_or(after.len(), |(idx, _)| idx);
    after.get(..word_end).filter(|w| !w.is_empty())
}

fn needle_boundaries_ok(lower: &str, needle: &str, start: usize, end: usize) -> bool {
    let left_needs_boundary = needle.chars().next().is_some_and(char::is_alphanumeric);
    let right_needs_boundary = needle
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric);
    let left_ok = !left_needs_boundary || left_boundary(lower, start);
    let right_ok = !right_needs_boundary || right_boundary(lower, end);
    left_ok && right_ok
}

fn left_boundary(text: &str, start: usize) -> bool {
    text.get(..start)
        .and_then(|s| s.chars().next_back())
        .is_none_or(|c| !c.is_alphanumeric() && c != '-')
}

fn right_boundary(text: &str, end: usize) -> bool {
    text.get(end..)
        .and_then(|s| s.chars().next())
        .is_none_or(|c| !c.is_alphanumeric() && c != '-')
}

fn has_word_boundaries(text: &str, start: usize, end: usize) -> bool {
    left_boundary(text, start) && right_boundary(text, end)
}

fn match_case(original: &str, replacement: &str) -> String {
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
    use craft_proof::ProofLang;

    use super::{
        EN_GUARDED_PATTERNS, EN_PATTERNS, ES_GUARDED_PATTERNS, ES_PATTERNS, PT_GUARDED_PATTERNS,
        PT_PATTERNS, build_automaton, check_paragraph,
    };
    use crate::RawFinding;

    #[test]
    fn every_language_automaton_builds() {
        let tables: [(&str, _, _); 3] = [
            ("en", EN_PATTERNS.as_slice(), EN_GUARDED_PATTERNS),
            ("pt", PT_PATTERNS.as_slice(), PT_GUARDED_PATTERNS),
            ("es", ES_PATTERNS.as_slice(), ES_GUARDED_PATTERNS),
        ];
        for (name, patterns, guarded) in tables {
            assert!(
                !patterns.is_empty(),
                "{name} contextual pattern table is empty"
            );
            let ac = build_automaton(patterns, guarded);
            assert!(ac.is_some(), "{name} contextual automaton failed to build");
            assert!(
                ac.is_some_and(|a| a.patterns_len() == patterns.len() + guarded.len()),
                "{name} automaton dropped needles"
            );
        }
    }

    fn assert_spans_valid(text: &str, findings: &[RawFinding]) {
        for f in findings {
            assert!(
                text.is_char_boundary(f.rel_start)
                    && text.is_char_boundary(f.rel_end)
                    && f.rel_start <= f.rel_end
                    && text.get(f.rel_start..f.rel_end).is_some(),
                "invalid UTF-8 span {}..{} for rule {} in {:?}",
                f.rel_start,
                f.rel_end,
                f.rule_id,
                text
            );
        }
    }

    fn has_finding(text: &str, findings: &[RawFinding], slice: &str, replacement: &str) -> bool {
        findings.iter().any(|f| {
            text.get(f.rel_start..f.rel_end) == Some(slice)
                && f.replacements.first().map(|r| r.text.as_str()) == Some(replacement)
        })
    }

    #[test]
    fn aho_corasick_automata_build_for_all_languages() {
        assert!(build_automaton(EN_PATTERNS.as_slice(), EN_GUARDED_PATTERNS).is_some());
        assert!(build_automaton(PT_PATTERNS.as_slice(), PT_GUARDED_PATTERNS).is_some());
        assert!(build_automaton(ES_PATTERNS.as_slice(), ES_GUARDED_PATTERNS).is_some());
    }

    #[test]
    fn overlapping_patterns_match_across_en_pt_es() {
        // EN: `"its a"` is a prefix of `"its an"`; `"lower then"` is inside `"slower then"`;
        // `"and than"` is inside `"now and than"`. Only overlapping search catches all three.
        let en_text = "Its an apple at a slower then usual pace now and than.";
        let en = check_paragraph(en_text, ProofLang::En);
        assert_spans_valid(en_text, &en);
        assert!(
            has_finding(en_text, &en, "Its", "It's"),
            "EN overlapping `its a` / `its an` missed: {en:?}"
        );
        assert!(
            has_finding(en_text, &en, "then", "than"),
            "EN overlapping `lower then` / `slower then` missed: {en:?}"
        );
        assert!(
            has_finding(en_text, &en, "than", "then"),
            "EN overlapping `and than` / `now and than` missed: {en:?}"
        );

        // PT-BR: `"cada vez mas"` overlaps `"mas claro"` (must deduplicate to 1 finding);
        // `"mas do que"` is inside `"nada mas do que"`.
        let pt_text = "Ficou cada vez mas claro e não pediu nada mas do que justiça.";
        let pt = check_paragraph(pt_text, ProofLang::Pt);
        assert_spans_valid(pt_text, &pt);
        let mas_hits: Vec<_> = pt
            .iter()
            .filter(|f| pt_text.get(f.rel_start..f.rel_end) == Some("mas"))
            .collect();
        assert_eq!(mas_hits.len(), 2, "expected 2 PT `mas` findings: {pt:?}");
        assert!(
            mas_hits
                .iter()
                .all(|f| f.replacements.first().map(|r| r.text.as_str()) == Some("mais")),
            "unexpected PT replacements: {mas_hits:?}"
        );

        // ES: `"de hay"` is a suffix of `"desde hay"`; `"la vaya"` is inside `"saltar la vaya"`.
        let es_text = "Vino desde hay para saltar la vaya.";
        let es = check_paragraph(es_text, ProofLang::Es);
        assert_spans_valid(es_text, &es);
        assert!(
            has_finding(es_text, &es, "hay", "ahí"),
            "ES overlapping `de hay` / `desde hay` missed: {es:?}"
        );
        assert!(
            has_finding(es_text, &es, "vaya", "valla"),
            "ES overlapping `la vaya` / `saltar la vaya` missed: {es:?}"
        );
    }

    #[test]
    fn case_folded_utf8_safety_with_expanding_and_shrinking_chars() {
        // `'İ'` expands 2 -> 3 bytes and `'ẞ'` shrinks 3 -> 2 bytes under `.to_lowercase()`.
        let en_text = "İstanbul ẞ Their is a bug and its an issue.";
        let en = check_paragraph(en_text, ProofLang::En);
        assert_spans_valid(en_text, &en);
        assert!(has_finding(en_text, &en, "Their", "There"));
        assert!(has_finding(en_text, &en, "its", "it's"));

        let pt_text = "İstanbul ẞ Ficou cada vez mas claro a anos porque?";
        let pt = check_paragraph(pt_text, ProofLang::Pt);
        assert_spans_valid(pt_text, &pt);
        assert!(has_finding(pt_text, &pt, "mas", "mais"));
        assert!(has_finding(pt_text, &pt, "a", "há"));
        assert!(has_finding(pt_text, &pt, "porque", "por quê"));

        let es_text = "İstanbul ẞ Haber si vino desde hay y tubo una idea.";
        let es = check_paragraph(es_text, ProofLang::Es);
        assert_spans_valid(es_text, &es);
        assert!(has_finding(es_text, &es, "Haber", "A ver"));
        assert!(has_finding(es_text, &es, "hay", "ahí"));
        assert!(has_finding(es_text, &es, "tubo", "tuvo"));
    }

    #[test]
    fn guarded_patterns_respect_preceding_and_following_blockers() {
        // EN guards
        let en_blocked = "We wonder weather patterns and are willing to except from this rule.";
        assert!(
            check_paragraph(en_blocked, ProofLang::En).is_empty(),
            "EN guarded blockers should suppress false positives"
        );
        let en_fire = "We wonder weather it works and are willing to except the offer.";
        let en_hits = check_paragraph(en_fire, ProofLang::En);
        assert_spans_valid(en_fire, &en_hits);
        assert!(has_finding(en_fire, &en_hits, "weather", "whether"));
        assert!(has_finding(en_fire, &en_hits, "except", "accept"));

        // PT-BR guards
        let pt_blocked = "Não tentei mais não, e falei pra agente federal hoje.";
        assert!(
            check_paragraph(pt_blocked, ProofLang::Pt).is_empty(),
            "PT-BR guarded blockers should suppress false positives"
        );
        let pt_fire = "Tentei mais não consegui, então liguei pra agente sair.";
        let pt_hits = check_paragraph(pt_fire, ProofLang::Pt);
        assert_spans_valid(pt_fire, &pt_hits);
        assert!(has_finding(pt_fire, &pt_hits, "mais", "mas"));
        assert!(has_finding(pt_fire, &pt_hits, "agente", "a gente"));

        // ES guards
        let es_blocked = "El tubo una fuga y ha te hecho una mano.";
        assert!(
            check_paragraph(es_blocked, ProofLang::Es).is_empty(),
            "ES guarded blockers should suppress false positives"
        );
        let es_fire = "Ella tubo una idea y te hecho una mano ahora.";
        let es_hits = check_paragraph(es_fire, ProofLang::Es);
        assert_spans_valid(es_fire, &es_hits);
        assert!(has_finding(es_fire, &es_hits, "tubo", "tuvo"));
        assert!(has_finding(es_fire, &es_hits, "hecho", "echo"));
    }
}
