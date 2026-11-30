use craft_proof::ProofLang;
use grammarcraft_core::{
    Audience, Confidence, Context, Formality, IssueCategory, Purpose, Replacement, Severity,
    WritingGoals,
};

use crate::RawFinding;
use crate::scoring::{has_uniform_sentence_rhythm, long_sentence_limit};

const REPETITION_WINDOW_WORDS: usize = 12;

const EN_REDUNDANCIES: &[(&str, &str)] = &[
    ("in spite of the fact that", "although"),
    ("in close proximity to", "near"),
    ("due to the fact that", "because"),
    ("at this point in time", "now"),
    ("at the present time", "currently"),
    ("has the ability to", "can"),
    ("for the purpose of", "for"),
    ("in the event that", "if"),
    ("a large number of", "many"),
    ("on a daily basis", "daily"),
    ("with regard to", "about"),
    ("in regard to", "about"),
    ("each and every", "each"),
    ("subsequent to", "after"),
    ("in order to", "to"),
    ("very unique", "unique"),
    ("prior to", "before"),
];

const PT_REDUNDANCIES: &[(&str, &str)] = &[
    ("devido ao fato de que", "porque"),
    ("no que diz respeito a", "quanto a"),
    ("tendo em vista que", "visto que"),
    ("na eventualidade de", "caso"),
    ("com o objetivo de", "para"),
    ("com o intuito de", "para"),
    ("entrar para dentro", "entrar"),
    ("no momento atual", "atualmente"),
    ("sair para fora", "sair"),
    ("elo de ligação", "elo"),
    ("a fim de que", "para que"),
    ("há anos atrás", "há anos"),
];

const ES_REDUNDANCIES: &[(&str, &str)] = &[
    ("debido al hecho de que", "porque"),
    ("en el momento actual", "actualmente"),
    ("en el caso de que", "si"),
    ("con respecto a", "sobre"),
    ("con el fin de", "para"),
];

const EN_NOMINALIZATIONS: &[(&str, &str)] = &[
    ("make a decision", "decide"),
    ("take into consideration", "consider"),
    ("perform an analysis", "analyze"),
    ("conduct an investigation", "investigate"),
    ("give an explanation", "explain"),
];

const PT_NOMINALIZATIONS: &[(&str, &str)] = &[
    ("fazer uma análise", "analisar"),
    ("tomar uma decisão", "decidir"),
    ("realizar uma verificação", "verificar"),
    ("dar uma olhada", "verificar"),
    ("fazer uma revisão", "revisar"),
];

const EN_VAGUE_VERBS: &[(&str, &str)] = &[
    ("do an analysis", "analyze"),
    ("make use of", "use"),
    ("have a discussion", "discuss"),
    ("give assistance", "assist"),
    ("provide support for", "support"),
    ("take a look at", "inspect"),
    ("reach an agreement", "agree"),
    ("do a review of", "review"),
];

const PT_VAGUE_VERBS: &[(&str, &str)] = &[
    ("fazer uso de", "usar"),
    ("ter uma conversa", "conversar"),
    ("dar suporte a", "apoiar"),
    ("tomar nota de", "anotar"),
    ("prestar auxílio a", "auxiliar"),
    ("realizar um estudo", "estudar"),
];

const ES_VAGUE_VERBS: &[(&str, &str)] = &[
    ("hacer un análisis", "analizar"),
    ("tomar una decisión", "decidir"),
    ("hacer uso de", "usar"),
    ("dar una respuesta", "responder"),
    ("realizar una revisión", "revisar"),
    ("tener una discusión", "discutir"),
];

const EN_WEAK_MODIFIERS: &[(&str, &str)] = &[
    ("very good", "excellent"),
    ("very important", "crucial"),
    ("very big", "huge"),
    ("very small", "tiny"),
    ("very fast", "rapid"),
    ("very bad", "terrible"),
    ("really good", "outstanding"),
    ("really important", "vital"),
];

const PT_WEAK_MODIFIERS: &[(&str, &str)] = &[
    ("muito bom", "excelente"),
    ("muito boa", "excelente"),
    ("muito importante", "crucial"),
    ("muito grande", "enorme"),
    ("muito pequeno", "minúsculo"),
    ("muito rápido", "veloz"),
    ("muito ruim", "péssimo"),
];

const ES_WEAK_MODIFIERS: &[(&str, &str)] = &[
    ("muy bueno", "excelente"),
    ("muy buena", "excelente"),
    ("muy importante", "fundamental"),
    ("muy grande", "enorme"),
    ("muy pequeño", "diminuto"),
    ("muy rápido", "veloz"),
    ("muy malo", "pésimo"),
];

const EN_HEDGING_FILLERS: &[&str] = &[
    "actually",
    "basically",
    "literally",
    "essentially",
    "honestly",
    "virtually",
];

const PT_HEDGING_FILLERS: &[&str] = &["basicamente", "literalmente", "sinceramente", "realmente"];

const ES_HEDGING_FILLERS: &[&str] = &["básicamente", "literalmente", "honestamente", "realmente"];

const EN_AUXILIARIES: &[&str] = &["is", "are", "was", "were", "be", "been", "being"];
const EN_IRREGULAR_PARTICIPLES: &[&str] = &[
    "written", "built", "made", "sent", "reviewed", "checked", "given", "taken", "shown", "found",
    "done", "seen", "known", "broken", "chosen", "spoken",
];
const EN_NOT_PARTICIPLES: &[&str] = &[
    "bed", "red", "need", "speed", "seed", "feed", "shed", "sled", "bleed", "breed", "hundred",
    "tired", "excited",
];

const PT_AUXILIARIES: &[&str] = &[
    "é", "são", "foi", "foram", "era", "eram", "será", "serão", "sendo", "sido",
];
const PT_IRREGULAR_PARTICIPLES: &[&str] = &[
    "feito", "feita", "feitos", "feitas", "escrito", "escrita", "dito", "dita", "visto", "vista",
    "aberto", "aberta", "posto", "posta",
];
const PT_NOT_PARTICIPLES: &[&str] = &[
    "estado",
    "lado",
    "resultado",
    "conteúdo",
    "sentido",
    "período",
    "rápido",
    "sólido",
    "válido",
    "líquido",
    "vida",
    "medida",
    "saída",
    "entrada",
    "partido",
    "marido",
];

const STOP_WORDS: &[&str] = &[
    "that", "this", "with", "from", "they", "them", "have", "were", "been", "will", "would",
    "could", "should", "there", "their", "about", "which", "when", "where", "what", "into", "very",
    "really", "para", "como", "mais", "muito", "fazer", "pela", "pelo", "pelos", "pelas", "sobre",
    "entre", "esta", "este", "isso", "isto", "esse", "essa", "aqui", "onde", "quando", "porque",
    "também", "muy",
];

#[derive(Clone, Copy)]
enum ClarityLang {
    En,
    Pt,
    Es,
}

struct PhraseRuleStyle {
    rule_id: &'static str,
    category: IssueCategory,
    severity: Severity,
    confidence: Confidence,
    title: &'static str,
}

pub(crate) fn check_paragraph(
    para_text: &str,
    lang: ProofLang,
    goals: WritingGoals,
) -> Vec<RawFinding> {
    let is_pt = is_portuguese(lang);
    let is_es = is_spanish(lang);
    let lang_kind = if is_pt {
        ClarityLang::Pt
    } else if is_es {
        ClarityLang::Es
    } else {
        ClarityLang::En
    };
    let mut out = Vec::new();
    check_redundancies(para_text, lang_kind, goals, &mut out);
    check_nominalizations(para_text, lang_kind, goals, &mut out);
    check_vague_verbs(para_text, lang_kind, goals, &mut out);
    check_weak_modifiers(para_text, lang_kind, goals, &mut out);
    check_hedging_fillers(para_text, lang_kind, goals, &mut out);
    check_passive_voice(para_text, is_pt, goals, &mut out);
    check_long_sentences(para_text, is_pt, goals, &mut out);
    check_monotonous_rhythm(para_text, is_pt, goals, &mut out);
    check_repetition(para_text, is_pt, &mut out);
    out
}

pub(crate) fn is_portuguese(lang: ProofLang) -> bool {
    matches!(lang, ProofLang::Pt)
        || lang
            .pack_locale()
            .is_some_and(|locale| locale.primary() == "pt")
}

pub(crate) fn is_spanish(lang: ProofLang) -> bool {
    matches!(
        lang,
        ProofLang::Es | ProofLang::EsMx | ProofLang::Es419 | ProofLang::EsUy
    ) || lang
        .pack_locale()
        .is_some_and(|locale| locale.primary() == "es")
}

fn check_redundancies(
    para_text: &str,
    lang: ClarityLang,
    goals: WritingGoals,
    out: &mut Vec<RawFinding>,
) {
    let elevated = goals.context != Context::Creative
        && (goals.audience == Audience::TechnicalExecutive
            || goals.purpose == Purpose::Persuade
            || (goals.context == Context::Corporate && goals.formality == Formality::Formal));
    let severity = if elevated {
        Severity::Warning
    } else {
        Severity::Suggestion
    };
    let (table, title) = match lang {
        ClarityLang::Pt => (PT_REDUNDANCIES, "Redundância"),
        ClarityLang::Es => (ES_REDUNDANCIES, "Concisión"),
        ClarityLang::En => (EN_REDUNDANCIES, "Conciseness"),
    };
    let style = PhraseRuleStyle {
        rule_id: "clarity.redundancy",
        category: IssueCategory::ClarityAndConciseness,
        severity,
        confidence: Confidence::High,
        title,
    };
    collect_phrase_matches(
        para_text,
        table,
        style,
        |_, suggested| match lang {
            ClarityLang::Pt => format!("Expressão prolixa ou redundante; prefira `{suggested}`."),
            ClarityLang::Es => format!("Expresión prolija o redundante; considere `{suggested}`."),
            ClarityLang::En => format!("Wordy or redundant phrasing; consider `{suggested}`."),
        },
        out,
    );
}

fn check_nominalizations(
    para_text: &str,
    lang: ClarityLang,
    goals: WritingGoals,
    out: &mut Vec<RawFinding>,
) {
    let (table, title) = match lang {
        ClarityLang::Pt => (PT_NOMINALIZATIONS, "Verbo direto"),
        ClarityLang::Es => return,
        ClarityLang::En => (EN_NOMINALIZATIONS, "Stronger verb"),
    };
    let severity =
        if goals.audience == Audience::TechnicalExecutive && goals.context != Context::Creative {
            Severity::Warning
        } else {
            Severity::Suggestion
        };
    let style = PhraseRuleStyle {
        rule_id: "clarity.nominalization",
        category: IssueCategory::ClarityAndConciseness,
        severity,
        confidence: Confidence::High,
        title,
    };
    collect_phrase_matches(
        para_text,
        table,
        style,
        |_, suggested| match lang {
            ClarityLang::Pt => {
                format!("Prefira o verbo direto `{suggested}` em vez da nominalização vaga.")
            }
            ClarityLang::En | ClarityLang::Es => {
                format!("Prefer the direct verb `{suggested}` over a vague nominalization.")
            }
        },
        out,
    );
}

fn check_vague_verbs(
    para_text: &str,
    lang: ClarityLang,
    goals: WritingGoals,
    out: &mut Vec<RawFinding>,
) {
    let elevated = goals.context != Context::Creative
        && (goals.purpose == Purpose::Persuade || goals.audience == Audience::TechnicalExecutive);
    let severity = if elevated {
        Severity::Warning
    } else {
        Severity::Suggestion
    };
    let (table, title) = match lang {
        ClarityLang::Pt => (PT_VAGUE_VERBS, "Verbo vago"),
        ClarityLang::Es => (ES_VAGUE_VERBS, "Verbo impreciso"),
        ClarityLang::En => (EN_VAGUE_VERBS, "Direct verb"),
    };
    let style = PhraseRuleStyle {
        rule_id: "clarity.vague_verb",
        category: IssueCategory::ClarityAndConciseness,
        severity,
        confidence: Confidence::High,
        title,
    };
    collect_phrase_matches(
        para_text,
        table,
        style,
        |_, suggested| match lang {
            ClarityLang::Pt => {
                format!("Substitua a locução genérica pelo verbo direto `{suggested}`.")
            }
            ClarityLang::Es => {
                format!("Prefiera el verbo directo `{suggested}` en lugar de la perífrasis.")
            }
            ClarityLang::En => {
                format!("Replace the weak verb phrase with direct `{suggested}`.")
            }
        },
        out,
    );
}

fn check_weak_modifiers(
    para_text: &str,
    lang: ClarityLang,
    goals: WritingGoals,
    out: &mut Vec<RawFinding>,
) {
    if goals.context == Context::Creative || goals.purpose == Purpose::Narrate {
        return;
    }
    let severity = if goals.purpose == Purpose::Persuade {
        Severity::Warning
    } else {
        Severity::Suggestion
    };
    let (table, title) = match lang {
        ClarityLang::Pt => (PT_WEAK_MODIFIERS, "Adjetivo mais preciso"),
        ClarityLang::Es => (ES_WEAK_MODIFIERS, "Adjetivo preciso"),
        ClarityLang::En => (EN_WEAK_MODIFIERS, "Stronger adjective"),
    };
    let style = PhraseRuleStyle {
        rule_id: "style.weak_modifier",
        category: IssueCategory::StyleAndVocabulary,
        severity,
        confidence: Confidence::Medium,
        title,
    };
    collect_phrase_matches(
        para_text,
        table,
        style,
        |original, suggested| match lang {
            ClarityLang::Pt => {
                format!("Substitua o intensificador fraco `{original}` por `{suggested}`.")
            }
            ClarityLang::Es => {
                format!("Sustituya el intensificador débil `{original}` por `{suggested}`.")
            }
            ClarityLang::En => {
                format!("Replace the weak modifier `{original}` with `{suggested}`.")
            }
        },
        out,
    );
}

fn check_hedging_fillers(
    para_text: &str,
    lang: ClarityLang,
    goals: WritingGoals,
    out: &mut Vec<RawFinding>,
) {
    if goals.context == Context::Creative
        || !matches!(goals.purpose, Purpose::Persuade | Purpose::Inform)
    {
        return;
    }
    let fillers = match lang {
        ClarityLang::Pt => PT_HEDGING_FILLERS,
        ClarityLang::Es => ES_HEDGING_FILLERS,
        ClarityLang::En => EN_HEDGING_FILLERS,
    };
    let hits: Vec<(usize, usize, &str)> = word_spans(para_text)
        .into_iter()
        .filter(|(_, _, word)| {
            let lower = word.to_lowercase();
            fillers.contains(&lower.as_str())
        })
        .collect();
    if hits.len() < 2 {
        return;
    }
    let severity =
        if goals.purpose == Purpose::Persuade || goals.audience == Audience::TechnicalExecutive {
            Severity::Warning
        } else {
            Severity::Suggestion
        };
    let title = match lang {
        ClarityLang::Pt => "Excesso de termo vago",
        ClarityLang::Es => "Exceso de muletilla",
        ClarityLang::En => "Hedging filler overuse",
    };
    for (start, end, word) in hits.into_iter().skip(1) {
        if has_overlapping_span(out, "style.hedging_filler", start, end) {
            continue;
        }
        let explanation = match lang {
            ClarityLang::Pt => {
                format!("O uso repetido de `{word}` enfraquece a clareza; considere removê-lo.")
            }
            ClarityLang::Es => {
                format!("El uso repetido de `{word}` resta fuerza; considere omitirlo.")
            }
            ClarityLang::En => {
                format!(
                    "Repeated hedging filler `{word}` weakens directness; consider removing it."
                )
            }
        };
        out.push(RawFinding {
            rule_id: "style.hedging_filler",
            category: IssueCategory::StyleAndVocabulary,
            severity,
            confidence: Confidence::Medium,
            rel_start: start,
            rel_end: end,
            title: title.to_owned(),
            explanation,
            replacements: Vec::new(),
        });
    }
}

fn collect_phrase_matches(
    para_text: &str,
    table: &[(&str, &str)],
    style: PhraseRuleStyle,
    explain: impl Fn(&str, &str) -> String,
    out: &mut Vec<RawFinding>,
) {
    let lower = para_text.to_lowercase();
    if lower.len() != para_text.len() {
        // Skip byte-offset alignment when case folding changes byte lengths.
        return;
    }
    for &(phrase, replacement) in table {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(phrase)) {
            let start = cursor + rel;
            let end = start + phrase.len();
            let mut matched = false;
            if is_word_boundary(&lower, start, end)
                && !has_overlapping_span(out, style.rule_id, start, end)
                && let Some(original) = para_text.get(start..end)
            {
                let suggested = match_initial_case(original, replacement);
                out.push(RawFinding {
                    rule_id: style.rule_id,
                    category: style.category,
                    severity: style.severity,
                    confidence: style.confidence,
                    rel_start: start,
                    rel_end: end,
                    title: style.title.to_owned(),
                    explanation: explain(original, &suggested),
                    replacements: vec![Replacement::new(suggested)],
                });
                matched = true;
            }
            cursor = if matched {
                end
            } else {
                next_char_boundary(&lower, start)
            };
        }
    }
}

fn has_overlapping_span(findings: &[RawFinding], rule_id: &str, start: usize, end: usize) -> bool {
    findings
        .iter()
        .any(|f| f.rule_id == rule_id && f.rel_start < end && start < f.rel_end)
}

fn next_char_boundary(text: &str, offset: usize) -> usize {
    text.get(offset..)
        .and_then(|rest| rest.chars().next())
        .map_or(text.len(), |ch| offset.saturating_add(ch.len_utf8()))
}

fn check_monotonous_rhythm(
    para_text: &str,
    is_pt: bool,
    goals: WritingGoals,
    out: &mut Vec<RawFinding>,
) {
    if goals.context == Context::Creative || goals.purpose == Purpose::Narrate {
        return;
    }
    let sentences = sentence_spans(para_text);
    let min_run = if matches!(goals.context, Context::Technical | Context::Academic)
        && goals.audience == Audience::Specialized
    {
        4
    } else {
        3
    };
    if sentences.len() < min_run {
        return;
    }

    let first_words: Vec<String> = sentences
        .iter()
        .map(|(_, _, s)| {
            word_spans(s)
                .first()
                .map(|(_, _, w)| w.to_lowercase())
                .unwrap_or_default()
        })
        .collect();
    let repeated_opener = first_words.windows(min_run).any(|win| {
        let first = &win[0];
        first.chars().count() >= 2 && win.iter().all(|w| w == first)
    });

    let word_counts: Vec<usize> = sentences
        .iter()
        .map(|(_, _, s)| word_spans(s).len())
        .collect();
    let uniform_length = has_uniform_sentence_rhythm(&word_counts, min_run);

    if (repeated_opener || uniform_length)
        && let (Some((first_start, _, _)), Some((_, last_end, _))) =
            (sentences.first(), sentences.last())
    {
        let (title, explanation) = if is_pt {
            (
                "Ritmo sintático monótono",
                if repeated_opener {
                    "Três ou mais frases seguidas começam com a mesma palavra; varie as aberturas."
                } else {
                    "Sequência de frases com extensão muito uniforme; alterne frases curtas e médias."
                },
            )
        } else {
            (
                "Monotonous sentence rhythm",
                if repeated_opener {
                    "Three or more consecutive sentences begin with the same word; vary sentence openings."
                } else {
                    "Consecutive sentences have nearly identical lengths; vary cadence for better flow."
                },
            )
        };
        out.push(RawFinding {
            rule_id: "clarity.monotonous_rhythm",
            category: IssueCategory::ClarityAndConciseness,
            severity: Severity::Suggestion,
            confidence: Confidence::Low,
            rel_start: *first_start,
            rel_end: *last_end,
            title: title.to_owned(),
            explanation: explanation.to_owned(),
            replacements: Vec::new(),
        });
    }
}

fn check_passive_voice(
    para_text: &str,
    is_pt: bool,
    goals: WritingGoals,
    out: &mut Vec<RawFinding>,
) {
    if goals.context == Context::Academic
        && goals.audience == Audience::Specialized
        && goals.purpose != Purpose::Persuade
    {
        return;
    }
    let severity = if goals.purpose == Purpose::Persuade && goals.context != Context::Creative {
        Severity::Warning
    } else {
        Severity::Suggestion
    };
    let spans = word_spans(para_text);
    for pair in spans.windows(2) {
        let (a_start, a_end, aux) = pair[0];
        let (_, p_end, part) = pair[1];
        if !gap_is_plain_spaces(para_text, a_end, pair[1].0) {
            continue;
        }
        let aux_lower = aux.to_lowercase();
        let part_lower = part.to_lowercase();
        let matched = if is_pt {
            PT_AUXILIARIES.contains(&aux_lower.as_str()) && is_pt_participle(&part_lower)
        } else {
            EN_AUXILIARIES.contains(&aux_lower.as_str()) && is_en_participle(&part_lower)
        };
        if matched {
            out.push(RawFinding {
                rule_id: "clarity.passive_voice",
                category: IssueCategory::ClarityAndConciseness,
                severity,
                confidence: Confidence::Medium,
                rel_start: a_start,
                rel_end: p_end,
                title: if is_pt {
                    "Voz passiva".to_owned()
                } else {
                    "Passive voice".to_owned()
                },
                explanation: if is_pt {
                    "Construção na voz passiva; considere reescrever na voz ativa para maior clareza."
                        .to_owned()
                } else {
                    "Passive voice construction; consider rewriting in active voice for directness."
                        .to_owned()
                },
                replacements: Vec::new(),
            });
        }
    }
}

fn check_long_sentences(
    para_text: &str,
    is_pt: bool,
    goals: WritingGoals,
    out: &mut Vec<RawFinding>,
) {
    let limit = long_sentence_limit(goals);
    for (start, end, sentence) in sentence_spans(para_text) {
        let word_count = word_spans(sentence).len();
        if word_count > limit {
            out.push(RawFinding {
                rule_id: "clarity.long_sentence",
                category: IssueCategory::ClarityAndConciseness,
                severity: Severity::Suggestion,
                confidence: Confidence::Medium,
                rel_start: start,
                rel_end: end,
                title: if is_pt {
                    "Frase longa".to_owned()
                } else {
                    "Long sentence".to_owned()
                },
                explanation: if is_pt {
                    format!(
                        "Esta frase tem {word_count} palavras (limite sugerido: {limit}); considere dividi-la."
                    )
                } else {
                    format!(
                        "This sentence has {word_count} words (suggested limit: {limit}); consider splitting it."
                    )
                },
                replacements: Vec::new(),
            });
        }
    }
}

fn check_repetition(para_text: &str, is_pt: bool, out: &mut Vec<RawFinding>) {
    let spans = word_spans(para_text);
    let mut recent: Vec<(usize, usize, String)> = Vec::new();
    for (idx, (start, end, word)) in spans.into_iter().enumerate() {
        if word.chars().count() < 4 {
            continue;
        }
        let lower = word.to_lowercase();
        if STOP_WORDS.contains(&lower.as_str()) {
            continue;
        }
        let repeated = recent.iter().any(|(prev_idx, prev_end, prev_word)| {
            let idiomatic_pair = para_text
                .get(*prev_end..start)
                .is_some_and(|gap| gap == " a ");
            !idiomatic_pair && idx - *prev_idx <= REPETITION_WINDOW_WORDS && prev_word == &lower
        });
        if repeated {
            out.push(RawFinding {
                rule_id: "style.repetition",
                category: IssueCategory::StyleAndVocabulary,
                severity: Severity::Suggestion,
                confidence: Confidence::Low,
                rel_start: start,
                rel_end: end,
                title: if is_pt {
                    "Repetição vocabular".to_owned()
                } else {
                    "Repeated word".to_owned()
                },
                explanation: if is_pt {
                    format!("A palavra `{word}` aparece repetida em curto intervalo; avalie usar um sinônimo.")
                } else {
                    format!("`{word}` is repeated nearby; consider varying your word choice.")
                },
                replacements: Vec::new(),
            });
        }
        recent.push((idx, end, lower));
        if recent.len() > REPETITION_WINDOW_WORDS {
            recent.remove(0);
        }
    }
}

fn is_en_participle(lower: &str) -> bool {
    if EN_IRREGULAR_PARTICIPLES.contains(&lower) {
        return true;
    }
    lower.ends_with("ed") && lower.len() >= 4 && !EN_NOT_PARTICIPLES.contains(&lower)
}

fn is_pt_participle(lower: &str) -> bool {
    if PT_IRREGULAR_PARTICIPLES.contains(&lower) {
        return true;
    }
    let suffix_match = ["ado", "ada", "ados", "adas", "ido", "ida", "idos", "idas"]
        .iter()
        .any(|suf| lower.ends_with(suf));
    suffix_match && lower.chars().count() >= 5 && !PT_NOT_PARTICIPLES.contains(&lower)
}

pub(crate) fn word_spans(text: &str) -> Vec<(usize, usize, &str)> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        let is_word = ch.is_alphanumeric() || ch == '-' || ch == '\'';
        match (start, is_word) {
            (None, true) => start = Some(idx),
            (Some(s), false) => {
                push_trimmed_word(text, s, idx, &mut spans);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        push_trimmed_word(text, s, text.len(), &mut spans);
    }
    spans
}

fn push_trimmed_word<'a>(
    text: &'a str,
    raw_start: usize,
    raw_end: usize,
    out: &mut Vec<(usize, usize, &'a str)>,
) {
    let Some(slice) = text.get(raw_start..raw_end) else {
        return;
    };
    let trimmed_start = slice.trim_start_matches(['-', '\'']);
    let lead = slice.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end_matches(['-', '\'']);
    if trimmed.is_empty() || !trimmed.chars().any(char::is_alphabetic) {
        return;
    }
    let start = raw_start + lead;
    let end = start + trimmed.len();
    out.push((start, end, trimmed));
}

fn sentence_spans(text: &str) -> Vec<(usize, usize, &str)> {
    let mut sentences = Vec::new();
    let mut start = 0usize;
    let mut chars = text.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if !matches!(ch, '.' | '!' | '?' | '…') {
            continue;
        }
        let end = idx + ch.len_utf8();
        let followed_by_space = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if followed_by_space {
            if let Some(raw) = text.get(start..end) {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    let lead = raw.len() - raw.trim_start().len();
                    let s = start + lead;
                    sentences.push((s, s + trimmed.len(), trimmed));
                }
            }
            start = end;
        }
    }
    if start < text.len()
        && let Some(raw) = text.get(start..)
    {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let lead = raw.len() - raw.trim_start().len();
            let s = start + lead;
            sentences.push((s, s + trimmed.len(), trimmed));
        }
    }
    sentences
}

fn gap_is_plain_spaces(text: &str, left_end: usize, right_start: usize) -> bool {
    text.get(left_end..right_start)
        .is_some_and(|gap| !gap.is_empty() && gap.chars().all(|c| c == ' '))
}

pub(crate) fn is_word_boundary(text: &str, start: usize, end: usize) -> bool {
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

pub(crate) fn match_initial_case(original: &str, replacement: &str) -> String {
    let mut alpha_count = 0usize;
    let mut all_upper = true;
    for ch in original.chars().filter(|c| c.is_alphabetic()) {
        alpha_count = alpha_count.saturating_add(1);
        if !ch.is_uppercase() {
            all_upper = false;
            break;
        }
    }
    if alpha_count >= 2 && all_upper {
        return replacement.to_uppercase();
    }
    let first_upper = original.chars().next().is_some_and(char::is_uppercase);
    if !first_upper {
        return replacement.to_owned();
    }
    let mut chars = replacement.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
