use std::collections::BTreeMap;

use craft_proof::ProofLang;
use grammarcraft_core::{
    Audience, Confidence, Context, Formality, IssueCategory, Purpose, Severity, TextSpan,
    ToneProfile, ToneSignal, ToneSignalKind, WritingGoals,
};

use crate::RawFinding;
use crate::case_fold::CaseFolded;
use crate::clarity::{is_portuguese, is_spanish, is_word_boundary, word_spans};
use crate::segmentation::paragraph_slices;

const MAX_DOMINANT_TONES: usize = 3;
const MAX_EVIDENCE_SPANS: usize = 8;
const REGISTER_THRESHOLD: usize = 2;

const CUE_WORDS: &[(&str, ToneSignalKind)] = &[
    ("maybe", ToneSignalKind::Hesitant),
    ("perhaps", ToneSignalKind::Hesitant),
    ("possibly", ToneSignalKind::Hesitant),
    ("talvez", ToneSignalKind::Hesitant),
    ("aparentemente", ToneSignalKind::Hesitant),
    ("quizás", ToneSignalKind::Hesitant),
    ("urgent", ToneSignalKind::Urgent),
    ("immediately", ToneSignalKind::Urgent),
    ("asap", ToneSignalKind::Urgent),
    ("urgente", ToneSignalKind::Urgent),
    ("imediatamente", ToneSignalKind::Urgent),
    ("inmediatamente", ToneSignalKind::Urgent),
    ("therefore", ToneSignalKind::Formal),
    ("furthermore", ToneSignalKind::Formal),
    ("regarding", ToneSignalKind::Formal),
    ("nevertheless", ToneSignalKind::Formal),
    ("accordingly", ToneSignalKind::Formal),
    ("hereby", ToneSignalKind::Formal),
    ("portanto", ToneSignalKind::Formal),
    ("conforme", ToneSignalKind::Formal),
    ("prezado", ToneSignalKind::Formal),
    ("estimado", ToneSignalKind::Formal),
    ("please", ToneSignalKind::Cordial),
    ("thank", ToneSignalKind::Cordial),
    ("thanks", ToneSignalKind::Cordial),
    ("appreciate", ToneSignalKind::Cordial),
    ("obrigado", ToneSignalKind::Cordial),
    ("obrigada", ToneSignalKind::Cordial),
    ("agradeço", ToneSignalKind::Cordial),
    ("gracias", ToneSignalKind::Cordial),
    ("agradezco", ToneSignalKind::Cordial),
    ("must", ToneSignalKind::Assertive),
    ("clearly", ToneSignalKind::Assertive),
    ("guarantee", ToneSignalKind::Assertive),
    ("devemos", ToneSignalKind::Assertive),
    ("claramente", ToneSignalKind::Assertive),
    ("garantimos", ToneSignalKind::Assertive),
    ("debemos", ToneSignalKind::Assertive),
    ("however", ToneSignalKind::Analytical),
    ("consequently", ToneSignalKind::Analytical),
    ("evidence", ToneSignalKind::Analytical),
    ("contudo", ToneSignalKind::Analytical),
    ("dados", ToneSignalKind::Analytical),
    ("evidência", ToneSignalKind::Analytical),
    ("evidencia", ToneSignalKind::Analytical),
    ("understand", ToneSignalKind::Empathetic),
    ("compreendo", ToneSignalKind::Empathetic),
    ("comprendo", ToneSignalKind::Empathetic),
    ("failed", ToneSignalKind::Critical),
    ("broken", ToneSignalKind::Critical),
    ("falhou", ToneSignalKind::Critical),
    ("falló", ToneSignalKind::Critical),
];

const FORMAL_WORD_CUES: &[(&str, usize)] = &[
    // EN
    ("therefore", 2),
    ("furthermore", 2),
    ("moreover", 2),
    ("consequently", 2),
    ("nevertheless", 2),
    ("nonetheless", 2),
    ("pursuant", 2),
    ("hereby", 2),
    ("herein", 2),
    ("aforementioned", 2),
    ("accordingly", 2),
    ("regarding", 2),
    ("concerning", 2),
    ("sincerely", 2),
    ("respectfully", 2),
    ("however", 1),
    ("shall", 1),
    ("methodology", 1),
    ("compliance", 1),
    // PT-BR
    ("portanto", 2),
    ("outrossim", 2),
    ("prezado", 2),
    ("prezada", 2),
    ("atenciosamente", 2),
    ("cordialmente", 2),
    ("conforme", 1),
    ("todavia", 1),
    ("entretanto", 1),
    ("contudo", 1),
    ("ademais", 1),
    // ES
    ("estimado", 2),
    ("estimada", 2),
    ("atentamente", 2),
    ("respetuosamente", 2),
    ("asimismo", 1),
    ("mediante", 1),
];

const FORMAL_PHRASE_CUES: &[(&str, usize)] = &[
    ("dear sir", 2),
    ("dear madam", 2),
    ("to whom it may concern", 2),
    ("with respect to", 2),
    ("in accordance with", 2),
    ("please be advised", 2),
    ("venho por meio", 2),
    ("diante do exposto", 2),
    ("em conformidade com", 2),
    ("por consiguiente", 2),
    ("no obstante", 2),
    ("sin embargo", 1),
    ("por lo tanto", 1),
    ("a quien corresponda", 2),
    ("de acuerdo con", 2),
];

const CASUAL_WORD_CUES: &[(&str, usize)] = &[
    // EN
    ("hey", 2),
    ("hiya", 2),
    ("yo", 2),
    ("folks", 2),
    ("guys", 2),
    ("yeah", 2),
    ("yep", 2),
    ("nope", 2),
    ("nah", 2),
    ("gonna", 2),
    ("wanna", 2),
    ("gotta", 2),
    ("dunno", 2),
    ("kinda", 2),
    ("sorta", 2),
    ("lol", 2),
    ("btw", 2),
    ("omg", 2),
    ("tbh", 2),
    ("fyi", 2),
    ("cool", 2),
    ("awesome", 2),
    ("ok", 1),
    ("okay", 1),
    ("stuff", 1),
    ("totally", 1),
    ("super", 1),
    ("don't", 1),
    ("can't", 1),
    ("won't", 1),
    ("isn't", 1),
    ("aren't", 1),
    ("didn't", 1),
    ("doesn't", 1),
    ("wasn't", 1),
    ("weren't", 1),
    ("it's", 1),
    ("i'm", 1),
    ("you're", 1),
    ("we're", 1),
    ("they're", 1),
    ("that's", 1),
    ("there's", 1),
    ("let's", 1),
    ("we've", 1),
    ("i've", 1),
    ("you've", 1),
    ("we'll", 1),
    ("i'll", 1),
    // PT-BR
    ("galera", 2),
    ("beleza", 2),
    ("valeu", 2),
    ("cara", 2),
    ("mano", 2),
    ("massa", 2),
    ("blz", 2),
    ("kkk", 2),
    ("rsrs", 2),
    ("pra", 2),
    ("pro", 2),
    ("tá", 2),
    ("tô", 2),
    ("né", 2),
    ("vc", 2),
    ("pq", 2),
    ("oi", 1),
    ("olá", 1),
    ("legal", 1),
    ("show", 1),
    ("top", 1),
    ("tipo", 1),
    // ES
    ("guay", 2),
    ("chido", 2),
    ("bacán", 2),
    ("chévere", 2),
    ("jajaja", 2),
    ("pa", 2),
    ("hola", 1),
    ("vale", 1),
    ("genial", 1),
    ("bueno", 1),
    ("buenísimo", 1),
    ("okey", 1),
];

const CASUAL_PHRASE_CUES: &[(&str, usize)] = &[("e aí", 2), ("a gente", 1), ("qué tal", 2)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Register {
    Formal,
    Casual,
}

#[derive(Default)]
struct RegisterScore {
    formal: usize,
    casual: usize,
    first_formal: Option<(usize, usize)>,
    first_casual: Option<(usize, usize)>,
}

struct ShiftContext {
    prev_index: usize,
    curr_index: usize,
    from: Register,
    to: Register,
    span_start: usize,
    span_end: usize,
}

pub(crate) fn analyze_tone(text: &str) -> ToneProfile {
    if text.trim().is_empty() {
        return ToneProfile::default();
    }
    let mut buckets: BTreeMap<ToneSignalKind, Vec<TextSpan>> = BTreeMap::new();
    for (start, end, word) in word_spans(text) {
        let lower = word.to_lowercase();
        if let Some((_, kind)) = CUE_WORDS.iter().find(|(cue, _)| *cue == lower)
            && let Ok(span) = TextSpan::new(text, start, end)
        {
            push_span(&mut buckets, *kind, span);
        }
    }
    for (idx, ch) in text.char_indices() {
        if ch == '!'
            && let Ok(span) = TextSpan::new(text, idx, idx + ch.len_utf8())
        {
            push_span(&mut buckets, ToneSignalKind::Urgent, span);
        }
    }

    let total_hits: usize = buckets.values().map(Vec::len).sum();
    if total_hits == 0 {
        return ToneProfile::default();
    }

    let mut signals: Vec<ToneSignal> = buckets
        .into_iter()
        .map(|(kind, evidence_spans)| {
            let share = (evidence_spans.len() * 100) / total_hits;
            let strength = u8::try_from(share.clamp(1, 100)).unwrap_or(100);
            ToneSignal {
                kind,
                strength,
                evidence_spans,
            }
        })
        .collect();
    signals.sort_by(|a, b| {
        b.strength
            .cmp(&a.strength)
            .then_with(|| a.kind.cmp(&b.kind))
    });
    signals.truncate(MAX_DOMINANT_TONES);

    ToneProfile { dominant: signals }
}

/// Detects abrupt cross-paragraph shifts between formal and casual registers
/// when `goals` expects consistent tone. Returned offsets are document-relative.
pub(crate) fn check_document_tone_shifts(
    text: &str,
    lang: ProofLang,
    goals: WritingGoals,
) -> Vec<RawFinding> {
    if !expects_consistent_tone(goals) {
        return Vec::new();
    }
    let paragraphs = paragraph_slices(text);
    if paragraphs.len() < 2 {
        return Vec::new();
    }

    let severity = shift_severity(goals);
    let mut findings = Vec::new();
    let mut prev_register: Option<(usize, Register)> = None;

    for (idx, (para_start, para_text)) in paragraphs.into_iter().enumerate() {
        let Some((reg, cue_start, cue_end)) = classify_paragraph(para_start, para_text) else {
            continue;
        };
        let para_num = idx.saturating_add(1);
        if let Some((prev_num, prev)) = prev_register
            && prev != reg
        {
            findings.push(build_shift_finding(
                ShiftContext {
                    prev_index: prev_num,
                    curr_index: para_num,
                    from: prev,
                    to: reg,
                    span_start: cue_start,
                    span_end: cue_end,
                },
                lang,
                severity,
            ));
        }
        prev_register = Some((para_num, reg));
    }

    findings
}

fn expects_consistent_tone(goals: WritingGoals) -> bool {
    if goals.context == Context::Creative || goals.purpose == Purpose::Narrate {
        return false;
    }
    !(goals.context == Context::Casual && goals.formality != Formality::Formal)
}

fn shift_severity(goals: WritingGoals) -> Severity {
    if goals.formality == Formality::Formal
        || (goals.audience == Audience::TechnicalExecutive && goals.context != Context::Creative)
    {
        Severity::Warning
    } else {
        Severity::Suggestion
    }
}

fn classify_paragraph(para_start: usize, para_text: &str) -> Option<(Register, usize, usize)> {
    let mut score = RegisterScore::default();
    score_word_cues(para_start, para_text, &mut score);
    score_phrase_cues(para_start, para_text, &mut score);
    score_casual_punctuation(para_start, para_text, &mut score);

    if score.formal >= REGISTER_THRESHOLD
        && score.formal >= score.casual.saturating_add(REGISTER_THRESHOLD)
        && let Some((start, end)) = score.first_formal
    {
        return Some((Register::Formal, start, end));
    }
    if score.casual >= REGISTER_THRESHOLD
        && score.casual >= score.formal.saturating_add(REGISTER_THRESHOLD)
        && let Some((start, end)) = score.first_casual
    {
        return Some((Register::Casual, start, end));
    }
    None
}

fn score_word_cues(para_start: usize, para_text: &str, score: &mut RegisterScore) {
    for (start, end, word) in word_spans(para_text) {
        let lower = word.to_lowercase();
        let abs_start = para_start.saturating_add(start);
        let abs_end = para_start.saturating_add(end);
        if let Some(&(_, weight)) = FORMAL_WORD_CUES.iter().find(|(cue, _)| *cue == lower) {
            score.formal = score.formal.saturating_add(weight);
            score.first_formal = earliest_span(score.first_formal, abs_start, abs_end);
        }
        if let Some(&(_, weight)) = CASUAL_WORD_CUES.iter().find(|(cue, _)| *cue == lower) {
            score.casual = score.casual.saturating_add(weight);
            score.first_casual = earliest_span(score.first_casual, abs_start, abs_end);
        }
    }
}

fn score_phrase_cues(para_start: usize, para_text: &str, score: &mut RegisterScore) {
    let folded = CaseFolded::new(para_text);
    let lower = folded.as_str();
    for &(phrase, weight) in FORMAL_PHRASE_CUES {
        if let Some((start, end)) = find_first_phrase(lower, phrase)
            && let Some((orig_start, orig_end)) = folded.map_range(para_text, start, end)
        {
            score.formal = score.formal.saturating_add(weight);
            score.first_formal = earliest_span(
                score.first_formal,
                para_start.saturating_add(orig_start),
                para_start.saturating_add(orig_end),
            );
        }
    }
    for &(phrase, weight) in CASUAL_PHRASE_CUES {
        if let Some((start, end)) = find_first_phrase(lower, phrase)
            && let Some((orig_start, orig_end)) = folded.map_range(para_text, start, end)
        {
            score.casual = score.casual.saturating_add(weight);
            score.first_casual = earliest_span(
                score.first_casual,
                para_start.saturating_add(orig_start),
                para_start.saturating_add(orig_end),
            );
        }
    }
}

fn score_casual_punctuation(para_start: usize, para_text: &str, score: &mut RegisterScore) {
    for marker in ["!!", "??", "!?"] {
        if let Some(rel) = para_text.find(marker) {
            let abs_start = para_start.saturating_add(rel);
            let abs_end = abs_start.saturating_add(marker.len());
            score.casual = score.casual.saturating_add(1);
            score.first_casual = earliest_span(score.first_casual, abs_start, abs_end);
            break;
        }
    }
}

fn find_first_phrase(lower: &str, phrase: &str) -> Option<(usize, usize)> {
    let mut cursor = 0usize;
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(phrase)) {
        let start = cursor + rel;
        let end = start + phrase.len();
        if is_word_boundary(lower, start, end) {
            return Some((start, end));
        }
        cursor = lower
            .get(start..)
            .and_then(|rest| rest.chars().next())
            .map_or(lower.len(), |ch| start.saturating_add(ch.len_utf8()));
    }
    None
}

fn earliest_span(
    current: Option<(usize, usize)>,
    start: usize,
    end: usize,
) -> Option<(usize, usize)> {
    match current {
        Some((prev_s, _)) if prev_s <= start => current,
        _ => Some((start, end)),
    }
}

fn build_shift_finding(ctx: ShiftContext, lang: ProofLang, severity: Severity) -> RawFinding {
    let is_pt = is_portuguese(lang);
    let is_es = is_spanish(lang);
    let (title, explanation) = if is_pt {
        let from_label = register_label_pt(ctx.from);
        let to_label = register_label_pt(ctx.to);
        (
            "Mudança abrupta de tom",
            format!(
                "Mudança abrupta do registro {from_label} (parágrafo {}) para o registro {to_label} (parágrafo {}); mantenha o tom consistente.",
                ctx.prev_index, ctx.curr_index
            ),
        )
    } else if is_es {
        let from_label = register_label_es(ctx.from);
        let to_label = register_label_es(ctx.to);
        (
            "Cambio abrupto de tono",
            format!(
                "Cambio abrupto del registro {from_label} (párrafo {}) al registro {to_label} (párrafo {}); mantenga un tono coherente.",
                ctx.prev_index, ctx.curr_index
            ),
        )
    } else {
        let from_label = register_label_en(ctx.from);
        let to_label = register_label_en(ctx.to);
        (
            "Abrupt tone shift",
            format!(
                "Abrupt shift from {from_label} (paragraph {}) to {to_label} register (paragraph {}); keep tone consistent with your writing goals.",
                ctx.prev_index, ctx.curr_index
            ),
        )
    };

    RawFinding {
        rule_id: "tone.formality_shift",
        category: IssueCategory::ToneAndAppropriateness,
        severity,
        confidence: Confidence::Medium,
        rel_start: ctx.span_start,
        rel_end: ctx.span_end,
        title: title.to_owned(),
        explanation,
        replacements: Vec::new(),
    }
}

const fn register_label_en(register: Register) -> &'static str {
    match register {
        Register::Formal => "formal",
        Register::Casual => "casual",
    }
}

const fn register_label_pt(register: Register) -> &'static str {
    match register {
        Register::Formal => "formal",
        Register::Casual => "informal",
    }
}

const fn register_label_es(register: Register) -> &'static str {
    match register {
        Register::Formal => "formal",
        Register::Casual => "informal",
    }
}

fn push_span(
    buckets: &mut BTreeMap<ToneSignalKind, Vec<TextSpan>>,
    kind: ToneSignalKind,
    span: TextSpan,
) {
    let entry = buckets.entry(kind).or_default();
    if entry.len() < MAX_EVIDENCE_SPANS {
        entry.push(span);
    }
}
