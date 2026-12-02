//! Clean-room whole-sentence clarity and conciseness rewrite foundation (PT-BR & EN-US).
//!
//! Designed around a stable [`RewriteReport`] / [`RewriteProposal`] contract so a future
//! local neural rewriter can plug into the exact same interface alongside or after these
//! high-precision deterministic rewrite passes.

use std::sync::OnceLock;

use grammarcraft_core::{TextSpan, byte_span_to_char_offsets};
use regex::Regex;

use crate::segmentation;

/// A single whole-sentence clarity/conciseness rewrite proposal anchored to the input text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteProposal {
    pub original: String,
    pub rewritten: String,
    pub reason: String,
    pub savings_chars: usize,
    pub start: usize,
    pub end: usize,
    pub char_start: usize,
    pub char_end: usize,
}

/// Complete rewrite output for a text buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteReport {
    pub language: String,
    pub proposals: Vec<RewriteProposal>,
}

#[derive(Clone, Copy)]
struct PhraseRule {
    pattern: &'static str,
    replacement: &'static str,
    reason: &'static str,
    guard_fem_adj_after: bool,
}

impl PhraseRule {
    const fn new(pattern: &'static str, replacement: &'static str, reason: &'static str) -> Self {
        Self {
            pattern,
            replacement,
            reason,
            guard_fem_adj_after: false,
        }
    }

    const fn guarded(
        pattern: &'static str,
        replacement: &'static str,
        reason: &'static str,
    ) -> Self {
        Self {
            pattern,
            replacement,
            reason,
            guard_fem_adj_after: true,
        }
    }
}

/// High-precision PT-BR clarity, conciseness, and pleonasm rules (ordered longest-first).
const PT_BR_RULES: &[PhraseRule] = &[
    PhraseRule::new(
        "tendo em consideração que",
        "porque",
        "Substitua \"tendo em consideração que\" por \"porque\".",
    ),
    PhraseRule::new(
        "realizar uma revisão dos",
        "revisar os",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "realizar uma revisão das",
        "revisar as",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "realizar uma revisão do",
        "revisar o",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "realizar uma revisão da",
        "revisar a",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "realizar uma revisão de",
        "revisar",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "no que diz respeito aos",
        "sobre os",
        "Simplifique \"no que diz respeito aos\" para \"sobre os\".",
    ),
    PhraseRule::new(
        "no que diz respeito às",
        "sobre as",
        "Simplifique \"no que diz respeito às\" para \"sobre as\".",
    ),
    PhraseRule::new(
        "no que diz respeito ao",
        "sobre o",
        "Simplifique \"no que diz respeito ao\" para \"sobre o\".",
    ),
    PhraseRule::new(
        "no que diz respeito à",
        "sobre a",
        "Simplifique \"no que diz respeito à\" para \"sobre a\".",
    ),
    PhraseRule::new(
        "no que diz respeito a",
        "sobre",
        "Simplifique \"no que diz respeito a\" para \"sobre\".",
    ),
    PhraseRule::new(
        "na eventualidade de que",
        "caso",
        "Simplifique \"na eventualidade de que\" para \"caso\".",
    ),
    PhraseRule::new(
        "fazer uma análise dos",
        "analisar os",
        "Prefira o verbo direto \"analisar\".",
    ),
    PhraseRule::new(
        "fazer uma análise das",
        "analisar as",
        "Prefira o verbo direto \"analisar\".",
    ),
    PhraseRule::new(
        "fazer uma análise do",
        "analisar o",
        "Prefira o verbo direto \"analisar\".",
    ),
    PhraseRule::new(
        "fazer uma análise da",
        "analisar a",
        "Prefira o verbo direto \"analisar\".",
    ),
    PhraseRule::new(
        "fazer uma análise de",
        "analisar",
        "Prefira o verbo direto \"analisar\".",
    ),
    PhraseRule::new(
        "fazer uma revisão dos",
        "revisar os",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "fazer uma revisão das",
        "revisar as",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "fazer uma revisão do",
        "revisar o",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "fazer uma revisão da",
        "revisar a",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "fazer uma revisão de",
        "revisar",
        "Prefira o verbo direto \"revisar\".",
    ),
    PhraseRule::new(
        "devido ao fato de que",
        "porque",
        "Simplifique \"devido ao fato de que\" para \"porque\".",
    ),
    PhraseRule::new(
        "levar em consideração",
        "considerar",
        "Prefira o verbo direto \"considerar\".",
    ),
    PhraseRule::new(
        "através do uso dos",
        "usando os",
        "Simplifique \"através do uso dos\" para \"usando os\".",
    ),
    PhraseRule::new(
        "através do uso das",
        "usando as",
        "Simplifique \"através do uso das\" para \"usando as\".",
    ),
    PhraseRule::new(
        "através do uso do",
        "usando o",
        "Simplifique \"através do uso do\" para \"usando o\".",
    ),
    PhraseRule::new(
        "através do uso da",
        "usando a",
        "Simplifique \"através do uso da\" para \"usando a\".",
    ),
    PhraseRule::new(
        "através do uso de",
        "usando",
        "Simplifique \"através do uso de\" para \"usando\".",
    ),
    PhraseRule::new(
        "com a finalidade de",
        "para",
        "Use \"para\" no lugar de \"com a finalidade de\".",
    ),
    PhraseRule::new(
        "na atual conjuntura",
        "hoje",
        "Simplifique \"na atual conjuntura\" para \"hoje\".",
    ),
    PhraseRule::new(
        "por intermédio dos",
        "pelos",
        "Simplifique \"por intermédio dos\" para \"pelos\".",
    ),
    PhraseRule::new(
        "por intermédio das",
        "pelas",
        "Simplifique \"por intermédio das\" para \"pelas\".",
    ),
    PhraseRule::new(
        "por intermédio do",
        "pelo",
        "Simplifique \"por intermédio do\" para \"pelo\".",
    ),
    PhraseRule::new(
        "por intermédio da",
        "pela",
        "Simplifique \"por intermédio da\" para \"pela\".",
    ),
    PhraseRule::new(
        "por intermédio de",
        "por",
        "Simplifique \"por intermédio de\" para \"por\".",
    ),
    PhraseRule::new(
        "tendo em vista que",
        "porque",
        "Substitua \"tendo em vista que\" por \"porque\".",
    ),
    PhraseRule::new(
        "entrar para dentro",
        "entrar",
        "Remova o pleonasmo em \"entrar para dentro\".",
    ),
    PhraseRule::new(
        "com o objetivo de",
        "para",
        "Use \"para\" no lugar de \"com o objetivo de\".",
    ),
    PhraseRule::new(
        "descer para baixo",
        "descer",
        "Remova o pleonasmo em \"descer para baixo\".",
    ),
    PhraseRule::new(
        "encarar de frente",
        "encarar",
        "Remova o pleonasmo em \"encarar de frente\".",
    ),
    PhraseRule::guarded(
        "tomar uma decisão",
        "decidir",
        "Prefira o verbo direto \"decidir\".",
    ),
    PhraseRule::new(
        "com o intuito de",
        "para",
        "Use \"para\" no lugar de \"com o intuito de\".",
    ),
    PhraseRule::new(
        "no que tange aos",
        "sobre os",
        "Simplifique \"no que tange aos\" para \"sobre os\".",
    ),
    PhraseRule::new(
        "no que tange às",
        "sobre as",
        "Simplifique \"no que tange às\" para \"sobre as\".",
    ),
    PhraseRule::new(
        "no que tange ao",
        "sobre o",
        "Simplifique \"no que tange ao\" para \"sobre o\".",
    ),
    PhraseRule::new(
        "no que tange à",
        "sobre a",
        "Simplifique \"no que tange à\" para \"sobre a\".",
    ),
    PhraseRule::new(
        "no que tange a",
        "sobre",
        "Simplifique \"no que tange a\" para \"sobre\".",
    ),
    PhraseRule::new(
        "pelo fato de que",
        "porque",
        "Simplifique \"pelo fato de que\" para \"porque\".",
    ),
    PhraseRule::new(
        "nos dias de hoje",
        "hoje",
        "Simplifique \"nos dias de hoje\" para \"hoje\".",
    ),
    PhraseRule::new(
        "no momento atual",
        "atualmente",
        "Simplifique \"no momento atual\" para \"atualmente\".",
    ),
    PhraseRule::new(
        "subir para cima",
        "subir",
        "Remova o pleonasmo em \"subir para cima\".",
    ),
    PhraseRule::new(
        "sair para fora",
        "sair",
        "Remova o pleonasmo em \"sair para fora\".",
    ),
    PhraseRule::new(
        "elo de ligação",
        "elo",
        "Remova o pleonasmo em \"elo de ligação\".",
    ),
    PhraseRule::new(
        "em virtude dos",
        "por causa dos",
        "Simplifique \"em virtude dos\" para \"por causa dos\".",
    ),
    PhraseRule::new(
        "em virtude das",
        "por causa das",
        "Simplifique \"em virtude das\" para \"por causa das\".",
    ),
    PhraseRule::new(
        "em virtude do",
        "por causa do",
        "Simplifique \"em virtude do\" para \"por causa do\".",
    ),
    PhraseRule::new(
        "em virtude da",
        "por causa da",
        "Simplifique \"em virtude da\" para \"por causa da\".",
    ),
    PhraseRule::new(
        "em virtude de",
        "por causa de",
        "Simplifique \"em virtude de\" para \"por causa de\".",
    ),
    PhraseRule::new(
        "no sentido de",
        "para",
        "Simplifique \"no sentido de\" para \"para\".",
    ),
    PhraseRule::new(
        "de maneira a",
        "para",
        "Simplifique \"de maneira a\" para \"para\".",
    ),
    PhraseRule::new(
        "de forma a",
        "para",
        "Simplifique \"de forma a\" para \"para\".",
    ),
    PhraseRule::new(
        "a fim de",
        "para",
        "Simplifique \"a fim de\" para \"para\".",
    ),
];

/// High-precision EN-US clarity and conciseness rules (ordered longest-first).
const EN_US_RULES: &[PhraseRule] = &[
    PhraseRule::new(
        "in spite of the fact that",
        "although",
        "Replace \"in spite of the fact that\" with \"although\".",
    ),
    PhraseRule::new(
        "take into consideration",
        "consider",
        "Use the direct verb \"consider\".",
    ),
    PhraseRule::new(
        "conduct an analysis of",
        "analyze",
        "Use the direct verb \"analyze\".",
    ),
    PhraseRule::new(
        "owing to the fact that",
        "because",
        "Replace \"owing to the fact that\" with \"because\".",
    ),
    PhraseRule::new(
        "due to the fact that",
        "because",
        "Replace \"due to the fact that\" with \"because\".",
    ),
    PhraseRule::new(
        "at this point in time",
        "now",
        "Replace \"at this point in time\" with \"now\".",
    ),
    PhraseRule::new(
        "at the present time",
        "now",
        "Replace \"at the present time\" with \"now\".",
    ),
    PhraseRule::new(
        "for the purpose of",
        "for",
        "Replace \"for the purpose of\" with \"for\".",
    ),
    PhraseRule::new(
        "has the ability to",
        "can",
        "Replace \"has the ability to\" with \"can\".",
    ),
    PhraseRule::new(
        "in the event that",
        "if",
        "Replace \"in the event that\" with \"if\".",
    ),
    PhraseRule::new(
        "a large number of",
        "many",
        "Replace \"a large number of\" with \"many\".",
    ),
    PhraseRule::new(
        "on a daily basis",
        "daily",
        "Replace \"on a daily basis\" with \"daily\".",
    ),
    PhraseRule::new(
        "with respect to",
        "about",
        "Replace \"with respect to\" with \"about\".",
    ),
    PhraseRule::new(
        "with regard to",
        "about",
        "Replace \"with regard to\" with \"about\".",
    ),
    PhraseRule::new(
        "make a decision",
        "decide",
        "Use the direct verb \"decide\".",
    ),
    PhraseRule::new("make use of", "use", "Use the direct verb \"use\"."),
    PhraseRule::new("in order to", "to", "Replace \"in order to\" with \"to\"."),
    PhraseRule::new(
        "prior to",
        "before",
        "Replace \"prior to\" with \"before\".",
    ),
];

const PT_FEM_ADJECTIVES_AFTER_DECISAO: &[&str] = &[
    "boa",
    "certa",
    "consciente",
    "correta",
    "definitiva",
    "difícil",
    "errada",
    "estratégica",
    "final",
    "importante",
    "informada",
    "melhor",
    "rápida",
    "urgente",
];

const ABBREVIATIONS: &[&str] = &[
    "sr.", "sra.", "dr.", "dra.", "prof.", "mr.", "mrs.", "ms.", "etc.", "e.g.", "i.e.", "vs.",
    "p.ex.",
];

/// Suggests whole-sentence clarity and conciseness rewrites for `text`.
///
/// Pass `"auto"` or `""` for `lang` to automatically detect PT-BR vs EN-US.
pub fn suggest_rewrites(text: &str, lang: &str) -> RewriteReport {
    let resolved_lang = resolve_language(text, lang);
    if text.trim().is_empty() {
        return RewriteReport {
            language: resolved_lang,
            proposals: Vec::new(),
        };
    }

    let is_pt = resolved_lang.to_ascii_lowercase().starts_with("pt");
    let is_en = resolved_lang.to_ascii_lowercase().starts_with("en");
    if !is_pt && !is_en {
        return RewriteReport {
            language: resolved_lang,
            proposals: Vec::new(),
        };
    }

    let mut proposals = Vec::new();
    for (para_start, para_text) in segmentation::paragraph_slices(text) {
        for (sent_rel_start, sent_rel_end) in split_sentence_spans(para_text) {
            let abs_start = para_start.saturating_add(sent_rel_start);
            let abs_end = para_start.saturating_add(sent_rel_end);
            let Some(original) = text.get(abs_start..abs_end) else {
                continue;
            };
            if original.is_empty() {
                continue;
            }
            if let Some((rewritten, reason)) = rewrite_sentence(original, is_pt) {
                let savings_chars = original
                    .chars()
                    .count()
                    .saturating_sub(rewritten.chars().count());
                let (char_start, char_end) = match TextSpan::new(text, abs_start, abs_end) {
                    Ok(span) => byte_span_to_char_offsets(text, span),
                    Err(_) => continue,
                };
                proposals.push(RewriteProposal {
                    original: original.to_owned(),
                    rewritten,
                    reason,
                    savings_chars,
                    start: abs_start,
                    end: abs_end,
                    char_start,
                    char_end,
                });
            }
        }
    }

    RewriteReport {
        language: resolved_lang,
        proposals,
    }
}

fn resolve_language(text: &str, lang: &str) -> String {
    let trimmed = lang.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return detect_language(text).to_owned();
    }
    let low = trimmed.to_ascii_lowercase();
    if low == "pt" || low == "pt-br" || low == "pt_br" {
        "pt-BR".to_owned()
    } else if low == "pt-pt" || low == "pt_pt" {
        "pt-PT".to_owned()
    } else if low == "en" || low == "en-us" || low == "en_us" {
        "en-US".to_owned()
    } else if low == "en-gb" || low == "en_gb" {
        "en-GB".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn detect_language(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    let pt_strong_chars = ['ç', 'ã', 'õ', 'ê', 'â', 'ô', 'à'];
    let pt_other_accents = ['á', 'é', 'í', 'ó', 'ú'];

    let mut pt_score: usize = lower
        .chars()
        .filter(|c| pt_strong_chars.contains(c))
        .count()
        * 3;
    pt_score += lower
        .chars()
        .filter(|c| pt_other_accents.contains(c))
        .count();
    let mut en_score: usize = 0;

    for word in lower.split(|c: char| !c.is_alphabetic()) {
        if word.is_empty() {
            continue;
        }
        if is_pt_indicator(word) {
            pt_score += 2;
        } else if is_en_indicator(word) {
            en_score += 2;
        }
    }

    if pt_score > en_score && pt_score >= 2 {
        "pt-BR"
    } else {
        "en-US"
    }
}

fn is_pt_indicator(word: &str) -> bool {
    matches!(
        word,
        "não"
            | "nao"
            | "você"
            | "voce"
            | "para"
            | "com"
            | "que"
            | "uma"
            | "dos"
            | "das"
            | "nos"
            | "nas"
            | "pelo"
            | "pela"
            | "mais"
            | "mas"
            | "isso"
            | "esse"
            | "essa"
            | "hoje"
            | "como"
            | "muito"
            | "também"
            | "tambem"
            | "tendo"
            | "vista"
            | "devido"
            | "fato"
            | "fim"
            | "sentido"
            | "objetivo"
            | "finalidade"
            | "intuito"
            | "respeito"
            | "tange"
            | "através"
            | "atraves"
            | "fazer"
            | "análise"
            | "analise"
            | "realizar"
            | "revisão"
            | "revisao"
            | "tomar"
            | "decisão"
            | "decisao"
            | "ligação"
            | "ligacao"
            | "encarar"
            | "frente"
            | "subir"
            | "cima"
            | "descer"
            | "baixo"
            | "entrar"
            | "dentro"
            | "sair"
            | "fora"
            | "atrás"
            | "atras"
            | "conjuntura"
            | "dias"
            | "virtude"
            | "intermédio"
            | "intermedio"
            | "forma"
            | "maneira"
            | "precisamos"
            | "equipe"
            | "projeto"
            | "relatório"
            | "relatorio"
            | "contrato"
            | "documento"
            | "nós"
            | "estamos"
            | "será"
            | "anos"
            | "meses"
            | "prazo"
            | "vamos"
    )
}

fn is_en_indicator(word: &str) -> bool {
    matches!(
        word,
        "the"
            | "that"
            | "this"
            | "with"
            | "for"
            | "from"
            | "order"
            | "fact"
            | "point"
            | "time"
            | "purpose"
            | "event"
            | "decision"
            | "analysis"
            | "regard"
            | "respect"
            | "number"
            | "ability"
            | "spite"
            | "prior"
            | "need"
            | "should"
            | "would"
            | "could"
            | "have"
            | "has"
            | "will"
            | "they"
            | "their"
            | "we"
            | "our"
            | "you"
            | "your"
            | "and"
            | "are"
            | "was"
            | "were"
    )
}

fn split_sentence_spans(para: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let bytes = para.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if matches!(b, b'.' | b'!' | b'?') {
            let mut punct_end = i + 1;
            while bytes
                .get(punct_end)
                .is_some_and(|c| matches!(c, b'.' | b'!' | b'?'))
            {
                punct_end += 1;
            }
            let followed_by_ws = bytes
                .get(punct_end)
                .is_some_and(|c| c.is_ascii_whitespace());
            if followed_by_ws && !ends_with_abbreviation(para.get(start..punct_end).unwrap_or("")) {
                push_trimmed_span(para, start, punct_end, &mut spans);
                let mut next = punct_end;
                while bytes.get(next).is_some_and(|c| c.is_ascii_whitespace()) {
                    next += 1;
                }
                start = next;
                i = next;
                continue;
            }
            i = punct_end;
            continue;
        }
        i += 1;
    }

    if start < para.len() {
        push_trimmed_span(para, start, para.len(), &mut spans);
    }
    spans
}

fn ends_with_abbreviation(slice: &str) -> bool {
    let Some(last_word) = slice.split_whitespace().last() else {
        return false;
    };
    let lower = last_word.to_ascii_lowercase();
    ABBREVIATIONS.contains(&lower.as_str())
}

fn push_trimmed_span(para: &str, raw_start: usize, raw_end: usize, out: &mut Vec<(usize, usize)>) {
    let Some(raw) = para.get(raw_start..raw_end) else {
        return;
    };
    let lead = raw.len() - raw.trim_start().len();
    let trail = raw.len() - raw.trim_end().len();
    let start = raw_start.saturating_add(lead);
    let end = raw_end.saturating_sub(trail);
    if start < end {
        out.push((start, end));
    }
}

fn rewrite_sentence(original: &str, is_pt: bool) -> Option<(String, String)> {
    let rules = if is_pt { PT_BR_RULES } else { EN_US_RULES };
    let mut current = original.to_owned();
    let mut reasons: Vec<&'static str> = Vec::new();

    if is_pt && let Some(next) = rewrite_pt_ha_atras(&current) {
        current = next;
        reasons.push("Remova o pleonasmo \"atrás\" após \"há\".");
    }

    for rule in rules {
        if let Some(next) = apply_phrase_rule(&current, *rule) {
            current = next;
            if !reasons.contains(&rule.reason) {
                reasons.push(rule.reason);
            }
        }
    }

    if reasons.is_empty() {
        return None;
    }

    let cleaned = normalize_sentence_spacing(&current, original);
    if normalize_for_compare(&cleaned) == normalize_for_compare(original) {
        return None;
    }
    if cleaned.chars().count() >= original.chars().count() {
        return None;
    }

    let reason = if reasons.len() == 1 {
        reasons[0].to_owned()
    } else if is_pt {
        "Simplifique expressões prolixas para deixar a frase mais clara e direta.".to_owned()
    } else {
        "Simplify wordy phrases for a clearer, more concise sentence.".to_owned()
    };

    Some((cleaned, reason))
}

fn pt_ha_atras_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(h[áa]\s+(?:[^\s,.;:!?]+\s+){0,3}(?:anos?|meses|mês|mes|dias?|semanas?|horas?))\s+atr[áa]s\b",
        )
        .ok()
    })
    .as_ref()
}

fn rewrite_pt_ha_atras(sentence: &str) -> Option<String> {
    let re = pt_ha_atras_regex()?;
    if !re.is_match(sentence) {
        return None;
    }
    let replaced = re.replace_all(sentence, "$1").into_owned();
    (replaced != sentence).then_some(replaced)
}

fn apply_phrase_rule(sentence: &str, rule: PhraseRule) -> Option<String> {
    let mut out = String::new();
    let mut cursor = 0usize;
    let mut matched_any = false;

    while let Some((start, end)) = find_phrase_match(sentence, cursor, rule.pattern) {
        if rule.guard_fem_adj_after
            && let Some(after) = sentence.get(end..)
            && starts_with_pt_fem_adj(after)
        {
            cursor = end;
            continue;
        }
        if let Some(prefix) = sentence.get(cursor..start) {
            out.push_str(prefix);
        }
        if let Some(matched) = sentence.get(start..end) {
            out.push_str(&preserve_casing(matched, rule.replacement));
        }
        cursor = end;
        matched_any = true;
    }

    if !matched_any {
        return None;
    }
    if let Some(tail) = sentence.get(cursor..) {
        out.push_str(tail);
    }
    Some(out)
}

fn starts_with_pt_fem_adj(after: &str) -> bool {
    let trimmed = after.trim_start();
    let word: String = trimmed
        .chars()
        .take_while(|c| c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect();
    !word.is_empty() && PT_FEM_ADJECTIVES_AFTER_DECISAO.contains(&word.as_str())
}

fn find_phrase_match(sentence: &str, from_byte: usize, pattern: &str) -> Option<(usize, usize)> {
    let tail = sentence.get(from_byte..)?;
    for (rel_idx, _) in tail.char_indices() {
        let abs_start = from_byte.saturating_add(rel_idx);
        if !is_left_word_boundary(sentence, abs_start) {
            continue;
        }
        if let Some(abs_end) = match_pattern_at(sentence, abs_start, pattern)
            && is_right_word_boundary(sentence, abs_end)
        {
            return Some((abs_start, abs_end));
        }
    }
    None
}

fn match_pattern_at(sentence: &str, start: usize, pattern: &str) -> Option<usize> {
    let slice = sentence.get(start..)?;
    let mut pat_chars = pattern.chars();

    for (rel_pos, ch) in slice.char_indices() {
        let mut matched_this_char = false;
        for lower_ch in ch.to_lowercase() {
            let expected = pat_chars.next()?;
            if lower_ch != expected {
                return None;
            }
            matched_this_char = true;
        }
        if !matched_this_char {
            return None;
        }
        let end_rel = rel_pos + ch.len_utf8();
        if pat_chars.as_str().is_empty() {
            return Some(start.saturating_add(end_rel));
        }
    }

    None
}

fn is_left_word_boundary(text: &str, byte_pos: usize) -> bool {
    if byte_pos == 0 {
        return true;
    }
    text.get(..byte_pos)
        .and_then(|prefix| prefix.chars().next_back())
        .is_none_or(|c| !is_word_char(c))
}

fn is_right_word_boundary(text: &str, byte_pos: usize) -> bool {
    if byte_pos >= text.len() {
        return true;
    }
    text.get(byte_pos..)
        .and_then(|suffix| suffix.chars().next())
        .is_none_or(|c| !is_word_char(c))
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn preserve_casing(matched: &str, replacement: &str) -> String {
    let alpha_count = matched.chars().filter(|c| c.is_alphabetic()).count();
    let all_upper = alpha_count >= 2
        && matched
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(char::is_uppercase);
    if all_upper {
        return replacement.to_uppercase();
    }
    let starts_upper = matched
        .chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(char::is_uppercase);
    if starts_upper {
        return capitalize_first(replacement);
    }
    replacement.to_owned()
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len());
    for c in first.to_uppercase() {
        out.push(c);
    }
    out.push_str(chars.as_str());
    out
}

fn normalize_sentence_spacing(text: &str, original: &str) -> String {
    let mut collapsed = String::with_capacity(text.len());
    let mut prev_space = false;
    for ch in text.trim().chars() {
        if ch == ' ' {
            if !prev_space {
                collapsed.push(' ');
                prev_space = true;
            }
        } else {
            if matches!(ch, ',' | '.' | ';' | ':' | '!' | '?') && collapsed.ends_with(' ') {
                collapsed.pop();
            }
            collapsed.push(ch);
            prev_space = false;
        }
    }
    let orig_starts_upper = original
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() && c.is_uppercase());
    if orig_starts_upper {
        capitalize_first(&collapsed)
    } else {
        collapsed
    }
}

fn normalize_for_compare(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::{RewriteReport, suggest_rewrites};

    fn first_rewritten(report: &RewriteReport) -> Option<&str> {
        report.proposals.first().map(|p| p.rewritten.as_str())
    }

    #[test]
    fn pt_br_rewrites_wordy_and_pleonastic_sentences() {
        let cases = [
            (
                "Tendo em vista que o prazo acabou, precisamos reagendar.",
                "Porque o prazo acabou, precisamos reagendar.",
            ),
            (
                "Tendo em consideração que choveu, adiamos a visita.",
                "Porque choveu, adiamos a visita.",
            ),
            (
                "Devido ao fato de que houve atraso, revisamos o cronograma.",
                "Porque houve atraso, revisamos o cronograma.",
            ),
            (
                "Pelo fato de que faltou luz, encerramos cedo.",
                "Porque faltou luz, encerramos cedo.",
            ),
            (
                "Escrevi este guia a fim de ajudar a equipe.",
                "Escrevi este guia para ajudar a equipe.",
            ),
            (
                "Trabalhamos no sentido de reduzir o tempo de resposta.",
                "Trabalhamos para reduzir o tempo de resposta.",
            ),
            (
                "Criamos o manual com o objetivo de padronizar o processo.",
                "Criamos o manual para padronizar o processo.",
            ),
            (
                "Ajustamos a rotina com a finalidade de ganhar agilidade.",
                "Ajustamos a rotina para ganhar agilidade.",
            ),
            (
                "Enviamos o resumo com o intuito de alinhar todos.",
                "Enviamos o resumo para alinhar todos.",
            ),
            (
                "No que diz respeito ao contrato, está tudo certo.",
                "Sobre o contrato, está tudo certo.",
            ),
            (
                "No que tange à entrega, mantemos a data.",
                "Sobre a entrega, mantemos a data.",
            ),
            (
                "Melhoramos a busca através do uso de índices locais.",
                "Melhoramos a busca usando índices locais.",
            ),
            (
                "Precisamos fazer uma análise do relatório hoje.",
                "Precisamos analisar o relatório hoje.",
            ),
            (
                "Vamos realizar uma revisão do contrato agora.",
                "Vamos revisar o contrato agora.",
            ),
            (
                "Precisamos tomar uma decisão sobre o prazo.",
                "Precisamos decidir sobre o prazo.",
            ),
            (
                "O diálogo é o elo de ligação entre as áreas.",
                "O diálogo é o elo entre as áreas.",
            ),
            (
                "Vamos encarar de frente esse desafio.",
                "Vamos encarar esse desafio.",
            ),
            (
                "Ela decidiu subir para cima e depois descer para baixo.",
                "Ela decidiu subir e depois descer.",
            ),
            (
                "Evite entrar para dentro ou sair para fora sem aviso.",
                "Evite entrar ou sair sem aviso.",
            ),
            (
                "Começamos o projeto há dois anos atrás.",
                "Começamos o projeto há dois anos.",
            ),
            (
                "Enviamos a proposta há 5 dias atrás.",
                "Enviamos a proposta há 5 dias.",
            ),
            (
                "Na atual conjuntura, precisamos ser objetivos.",
                "Hoje, precisamos ser objetivos.",
            ),
            (
                "Nos dias de hoje, o tempo é escasso.",
                "Hoje, o tempo é escasso.",
            ),
            (
                "O voo atrasou em virtude da chuva.",
                "O voo atrasou por causa da chuva.",
            ),
            (
                "Enviamos o aviso por intermédio do sistema.",
                "Enviamos o aviso pelo sistema.",
            ),
            (
                "Ajustamos a API de forma a reduzir a latência.",
                "Ajustamos a API para reduzir a latência.",
            ),
            (
                "Organizamos o texto de maneira a facilitar a leitura.",
                "Organizamos o texto para facilitar a leitura.",
            ),
        ];

        for (input, expected) in cases {
            let report = suggest_rewrites(input, "pt-BR");
            assert_eq!(report.language, "pt-BR");
            assert_eq!(
                first_rewritten(&report),
                Some(expected),
                "unexpected rewrite for PT-BR input: {input}"
            );
            let Some(proposal) = report.proposals.first() else {
                continue;
            };
            assert_eq!(proposal.original, input);
            assert!(proposal.savings_chars > 0);
            assert_eq!(&input[proposal.start..proposal.end], input);
            assert_eq!(proposal.char_start, 0);
            assert_eq!(proposal.char_end, input.chars().count());
        }
    }

    #[test]
    fn en_us_rewrites_wordy_sentences() {
        let cases = [
            (
                "In order to ship faster, we simplified the build.",
                "To ship faster, we simplified the build.",
            ),
            (
                "Due to the fact that it rained, we stayed inside.",
                "Because it rained, we stayed inside.",
            ),
            (
                "Owing to the fact that latency spiked, we rolled back.",
                "Because latency spiked, we rolled back.",
            ),
            (
                "At this point in time, the release is ready.",
                "Now, the release is ready.",
            ),
            (
                "At the present time, we support Linux and macOS.",
                "Now, we support Linux and macOS.",
            ),
            (
                "We built this tool for the purpose of testing.",
                "We built this tool for testing.",
            ),
            (
                "In the event that it fails, retry once.",
                "If it fails, retry once.",
            ),
            (
                "We must make a decision by Friday.",
                "We must decide by Friday.",
            ),
            (
                "The team will conduct an analysis of the logs.",
                "The team will analyze the logs.",
            ),
            (
                "With regard to pricing, nothing changed.",
                "About pricing, nothing changed.",
            ),
            (
                "With respect to security, tokens stay local.",
                "About security, tokens stay local.",
            ),
            (
                "A large number of users prefer local checks.",
                "Many users prefer local checks.",
            ),
            (
                "This module has the ability to run offline.",
                "This module can run offline.",
            ),
            (
                "In spite of the fact that it was late, we finished.",
                "Although it was late, we finished.",
            ),
            (
                "Test the build prior to release.",
                "Test the build before release.",
            ),
        ];

        for (input, expected) in cases {
            let report = suggest_rewrites(input, "en-US");
            assert_eq!(report.language, "en-US");
            assert_eq!(
                first_rewritten(&report),
                Some(expected),
                "unexpected rewrite for EN-US input: {input}"
            );
            let Some(proposal) = report.proposals.first() else {
                continue;
            };
            assert!(proposal.savings_chars > 0);
            assert_eq!(&input[proposal.start..proposal.end], input);
        }
    }

    #[test]
    fn auto_detects_language_and_skips_clean_sentences() {
        let pt_auto = suggest_rewrites(
            "Tendo em vista que o relatório está pronto, podemos enviar.",
            "auto",
        );
        assert_eq!(pt_auto.language, "pt-BR");
        assert_eq!(pt_auto.proposals.len(), 1);

        let en_auto = suggest_rewrites("In order to finish on time, start early.", "");
        assert_eq!(en_auto.language, "en-US");
        assert_eq!(en_auto.proposals.len(), 1);

        let clean_pt = suggest_rewrites("O relatório está claro e pronto para envio.", "pt-BR");
        assert!(clean_pt.proposals.is_empty());

        let clean_en = suggest_rewrites("The report is concise and ready to ship.", "en-US");
        assert!(clean_en.proposals.is_empty());
    }

    #[test]
    fn multi_sentence_byte_and_char_offsets_are_exact_with_unicode() {
        let text = "Olá, equipe! Tendo em vista que o prazo acabou, precisamos reagendar.\n\nO restante está ótimo.";
        let report = suggest_rewrites(text, "pt-BR");
        assert_eq!(report.proposals.len(), 1);
        let Some(p) = report.proposals.first() else {
            return;
        };
        assert_eq!(
            &text[p.start..p.end],
            "Tendo em vista que o prazo acabou, precisamos reagendar."
        );
        assert_eq!(p.rewritten, "Porque o prazo acabou, precisamos reagendar.");
        let chars: Vec<char> = text.chars().collect();
        let slice_by_chars: String = chars[p.char_start..p.char_end].iter().collect();
        assert_eq!(slice_by_chars, p.original);
    }

    #[test]
    fn does_not_mangle_tomar_uma_decisao_with_following_feminine_adjective() {
        let report = suggest_rewrites("Precisamos tomar uma decisão rápida.", "pt-BR");
        assert!(report.proposals.is_empty());
    }
}
