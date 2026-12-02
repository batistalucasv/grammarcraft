use craft_proof::ProofLang;
use grammarcraft_core::{
    Audience, Confidence, Context, Formality, IssueCategory, Purpose, Replacement, Severity,
    WritingGoals,
};

use crate::RawFinding;
use crate::case_fold::CaseFolded;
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
    ("salir hacia afuera", "salir"),
    ("entrar hacia adentro", "entrar"),
    ("hace años atrás", "hace años"),
    ("con respecto a", "sobre"),
    ("con el fin de", "para"),
    ("a fin de que", "para que"),
];

const EN_NOMINALIZATIONS: &[(&str, &str)] = &[
    ("make a decision", "decide"),
    ("take into consideration", "consider"),
    ("perform an analysis", "analyze"),
    ("conduct an investigation", "investigate"),
    ("give an explanation", "explain"),
    ("reach a conclusion", "conclude"),
    ("provide a recommendation", "recommend"),
    ("perform an evaluation", "evaluate"),
    ("make an adjustment", "adjust"),
    ("make an improvement", "improve"),
];

const PT_NOMINALIZATIONS: &[(&str, &str)] = &[
    ("fazer uma análise", "analisar"),
    ("tomar uma decisão", "decidir"),
    ("realizar uma verificação", "verificar"),
    ("dar uma olhada", "verificar"),
    ("fazer uma revisão", "revisar"),
    ("chegar a uma conclusão", "concluir"),
    ("fazer uma recomendação", "recomendar"),
    ("realizar uma avaliação", "avaliar"),
    ("dar uma explicação", "explicar"),
    ("levar em consideração", "considerar"),
];

const ES_NOMINALIZATIONS: &[(&str, &str)] = &[
    ("llegar a una conclusión", "concluir"),
    ("dar una explicación", "explicar"),
    ("realizar una evaluación", "evaluar"),
    ("hacer una recomendación", "recomendar"),
    ("tomar en consideración", "considerar"),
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
    "done", "seen", "known", "broken", "chosen", "spoken", "drawn", "driven", "sold", "told",
    "kept", "held", "led", "paid", "read", "run", "set",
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
        ClarityLang::Es => (ES_NOMINALIZATIONS, "Verbo directo"),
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
            ClarityLang::Es => {
                format!(
                    "Prefiera el verbo directo `{suggested}` en lugar de la nominalización vaga."
                )
            }
            ClarityLang::En => {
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
    let folded = CaseFolded::new(para_text);
    let lower = folded.as_str();
    for &(phrase, replacement) in table {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(phrase)) {
            let start = cursor + rel;
            let end = start + phrase.len();
            let mut matched = false;
            if is_word_boundary(lower, start, end)
                && let Some((orig_start, orig_end, original)) =
                    folded.map_slice(para_text, start, end)
                && !has_overlapping_span(out, style.rule_id, orig_start, orig_end)
            {
                let suggested = match_initial_case(original, replacement);
                out.push(RawFinding {
                    rule_id: style.rule_id,
                    category: style.category,
                    severity: style.severity,
                    confidence: style.confidence,
                    rel_start: orig_start,
                    rel_end: orig_end,
                    title: style.title.to_owned(),
                    explanation: explain(original, &suggested),
                    replacements: vec![Replacement::new(suggested)],
                });
                matched = true;
            }
            cursor = if matched {
                end
            } else {
                next_char_boundary(lower, start)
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
    for idx in 0..spans.len().saturating_sub(1) {
        let (Some(&(a_start, a_end, aux)), Some(&(p_start, p_end, part))) =
            (spans.get(idx), spans.get(idx + 1))
        else {
            continue;
        };
        if !gap_is_plain_spaces(para_text, a_end, p_start) {
            continue;
        }
        let aux_lower = aux.to_lowercase();
        let part_lower = part.to_lowercase();
        let matched = if is_pt {
            PT_AUXILIARIES.contains(&aux_lower.as_str()) && is_pt_participle(&part_lower)
        } else {
            EN_AUXILIARIES.contains(&aux_lower.as_str()) && is_en_participle(&part_lower)
        };
        if !matched {
            continue;
        }
        let rewrite = if is_pt {
            try_pt_active_rewrite(para_text, &spans, idx, &aux_lower, &part_lower)
        } else {
            try_en_active_rewrite(para_text, &spans, idx, &aux_lower, &part_lower)
        };
        let (rel_start, rel_end, replacements) = match rewrite {
            Some((start, end, active)) => (start, end, vec![Replacement::new(active)]),
            None => (a_start, p_end, Vec::new()),
        };
        out.push(RawFinding {
            rule_id: "clarity.passive_voice",
            category: IssueCategory::ClarityAndConciseness,
            severity,
            confidence: Confidence::Medium,
            rel_start,
            rel_end,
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
            replacements,
        });
    }
}

struct EnVerbForms {
    participle: &'static str,
    past: &'static str,
    present_3sg: &'static str,
    present_base: &'static str,
}

const EN_ACTIVE_VERBS: &[EnVerbForms] = &[
    EnVerbForms {
        participle: "written",
        past: "wrote",
        present_3sg: "writes",
        present_base: "write",
    },
    EnVerbForms {
        participle: "built",
        past: "built",
        present_3sg: "builds",
        present_base: "build",
    },
    EnVerbForms {
        participle: "made",
        past: "made",
        present_3sg: "makes",
        present_base: "make",
    },
    EnVerbForms {
        participle: "sent",
        past: "sent",
        present_3sg: "sends",
        present_base: "send",
    },
    EnVerbForms {
        participle: "found",
        past: "found",
        present_3sg: "finds",
        present_base: "find",
    },
    EnVerbForms {
        participle: "broken",
        past: "broke",
        present_3sg: "breaks",
        present_base: "break",
    },
    EnVerbForms {
        participle: "chosen",
        past: "chose",
        present_3sg: "chooses",
        present_base: "choose",
    },
    EnVerbForms {
        participle: "taken",
        past: "took",
        present_3sg: "takes",
        present_base: "take",
    },
    EnVerbForms {
        participle: "given",
        past: "gave",
        present_3sg: "gives",
        present_base: "give",
    },
    EnVerbForms {
        participle: "done",
        past: "did",
        present_3sg: "does",
        present_base: "do",
    },
    EnVerbForms {
        participle: "seen",
        past: "saw",
        present_3sg: "sees",
        present_base: "see",
    },
    EnVerbForms {
        participle: "drawn",
        past: "drew",
        present_3sg: "draws",
        present_base: "draw",
    },
    EnVerbForms {
        participle: "driven",
        past: "drove",
        present_3sg: "drives",
        present_base: "drive",
    },
    EnVerbForms {
        participle: "shown",
        past: "showed",
        present_3sg: "shows",
        present_base: "show",
    },
    EnVerbForms {
        participle: "known",
        past: "knew",
        present_3sg: "knows",
        present_base: "know",
    },
    EnVerbForms {
        participle: "sold",
        past: "sold",
        present_3sg: "sells",
        present_base: "sell",
    },
    EnVerbForms {
        participle: "told",
        past: "told",
        present_3sg: "tells",
        present_base: "tell",
    },
    EnVerbForms {
        participle: "kept",
        past: "kept",
        present_3sg: "keeps",
        present_base: "keep",
    },
    EnVerbForms {
        participle: "held",
        past: "held",
        present_3sg: "holds",
        present_base: "hold",
    },
    EnVerbForms {
        participle: "led",
        past: "led",
        present_3sg: "leads",
        present_base: "lead",
    },
    EnVerbForms {
        participle: "paid",
        past: "paid",
        present_3sg: "pays",
        present_base: "pay",
    },
    EnVerbForms {
        participle: "read",
        past: "read",
        present_3sg: "reads",
        present_base: "read",
    },
    EnVerbForms {
        participle: "run",
        past: "ran",
        present_3sg: "runs",
        present_base: "run",
    },
    EnVerbForms {
        participle: "set",
        past: "set",
        present_3sg: "sets",
        present_base: "set",
    },
    EnVerbForms {
        participle: "spoken",
        past: "spoke",
        present_3sg: "speaks",
        present_base: "speak",
    },
];

struct PtVerbForms {
    stem: &'static str,
    past_3sg: &'static str,
    past_3pl: &'static str,
    present_3sg: &'static str,
    present_3pl: &'static str,
}

const PT_ACTIVE_VERBS: &[PtVerbForms] = &[
    PtVerbForms {
        stem: "escrit",
        past_3sg: "escreveu",
        past_3pl: "escreveram",
        present_3sg: "escreve",
        present_3pl: "escrevem",
    },
    PtVerbForms {
        stem: "feit",
        past_3sg: "fez",
        past_3pl: "fizeram",
        present_3sg: "faz",
        present_3pl: "fazem",
    },
    PtVerbForms {
        stem: "enviad",
        past_3sg: "enviou",
        past_3pl: "enviaram",
        present_3sg: "envia",
        present_3pl: "enviam",
    },
    PtVerbForms {
        stem: "criad",
        past_3sg: "criou",
        past_3pl: "criaram",
        present_3sg: "cria",
        present_3pl: "criam",
    },
    PtVerbForms {
        stem: "aprovad",
        past_3sg: "aprovou",
        past_3pl: "aprovaram",
        present_3sg: "aprova",
        present_3pl: "aprovam",
    },
    PtVerbForms {
        stem: "revisad",
        past_3sg: "revisou",
        past_3pl: "revisaram",
        present_3sg: "revisa",
        present_3pl: "revisam",
    },
    PtVerbForms {
        stem: "corrigid",
        past_3sg: "corrigiu",
        past_3pl: "corrigiram",
        present_3sg: "corrige",
        present_3pl: "corrigem",
    },
    PtVerbForms {
        stem: "abert",
        past_3sg: "abriu",
        past_3pl: "abriram",
        present_3sg: "abre",
        present_3pl: "abrem",
    },
    PtVerbForms {
        stem: "fechad",
        past_3sg: "fechou",
        past_3pl: "fecharam",
        present_3sg: "fecha",
        present_3pl: "fecham",
    },
    PtVerbForms {
        stem: "publicad",
        past_3sg: "publicou",
        past_3pl: "publicaram",
        present_3sg: "publica",
        present_3pl: "publicam",
    },
    PtVerbForms {
        stem: "construíd",
        past_3sg: "construiu",
        past_3pl: "construíram",
        present_3sg: "constrói",
        present_3pl: "constroem",
    },
    PtVerbForms {
        stem: "dit",
        past_3sg: "disse",
        past_3pl: "disseram",
        present_3sg: "diz",
        present_3pl: "dizem",
    },
    PtVerbForms {
        stem: "vist",
        past_3sg: "viu",
        past_3pl: "viram",
        present_3sg: "vê",
        present_3pl: "veem",
    },
    PtVerbForms {
        stem: "post",
        past_3sg: "pôs",
        past_3pl: "puseram",
        present_3sg: "põe",
        present_3pl: "põem",
    },
    PtVerbForms {
        stem: "recebid",
        past_3sg: "recebeu",
        past_3pl: "receberam",
        present_3sg: "recebe",
        present_3pl: "recebem",
    },
    PtVerbForms {
        stem: "produzid",
        past_3sg: "produziu",
        past_3pl: "produziram",
        present_3sg: "produz",
        present_3pl: "produzem",
    },
    PtVerbForms {
        stem: "definid",
        past_3sg: "definiu",
        past_3pl: "definiram",
        present_3sg: "define",
        present_3pl: "definem",
    },
    PtVerbForms {
        stem: "concluíd",
        past_3sg: "concluiu",
        past_3pl: "concluíram",
        present_3sg: "conclui",
        present_3pl: "concluem",
    },
];

const EN_FALSE_AGENT_WORDS: &[&str] = &[
    "tomorrow",
    "today",
    "tonight",
    "yesterday",
    "noon",
    "midnight",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "next",
    "now",
    "then",
    "hand",
    "email",
    "e-mail",
    "mail",
    "phone",
    "fax",
    "post",
    "mistake",
    "accident",
    "chance",
    "default",
    "design",
    "far",
    "heart",
    "law",
    "nature",
    "proxy",
    "force",
    "virtue",
    "means",
    "way",
    "example",
    "car",
    "bus",
    "train",
    "plane",
    "foot",
    "air",
    "sea",
    "land",
    "water",
    "fire",
    "definition",
    "contrast",
    "comparison",
    "extension",
    "all",
];

const PT_FALSE_AGENT_WORDS: &[&str] = &[
    "acaso",
    "acidente",
    "engano",
    "erro",
    "exemplo",
    "favor",
    "fim",
    "hora",
    "isso",
    "aqui",
    "ali",
    "lá",
    "meio",
    "completo",
    "extenso",
    "escrito",
    "telefone",
    "email",
    "e-mail",
    "carta",
    "correio",
    "mão",
    "lei",
    "definição",
    "natureza",
    "amanhã",
    "hoje",
    "ontem",
];

const EN_CLAUSE_CONJUNCTIONS: &[&str] = &[
    "because", "when", "while", "if", "although", "though", "since", "after", "before", "unless",
    "and", "but", "or", "so", "yet", "that",
];

const PT_CLAUSE_CONJUNCTIONS: &[&str] = &[
    "porque", "quando", "enquanto", "se", "embora", "como", "depois", "antes", "e", "mas", "ou",
    "que",
];

const LOWERCASE_SUBJECT_LEADERS: &[&str] = &[
    "the", "a", "an", "this", "that", "these", "those", "my", "our", "your", "his", "her", "their",
    "its", "some", "each", "every", "all", "many", "several", "both", "i", "he", "she", "we",
    "they", "o", "a", "os", "as", "um", "uma", "uns", "umas", "este", "esta", "estes", "estas",
    "esse", "essa", "esses", "essas", "isto", "isso", "meu", "minha", "meus", "minhas", "nosso",
    "nossa", "nossos", "nossas", "seu", "sua", "seus", "suas", "eu", "ele", "ela", "nós", "eles",
    "elas",
];

fn try_en_active_rewrite(
    para_text: &str,
    spans: &[(usize, usize, &str)],
    aux_idx: usize,
    aux_lower: &str,
    part_lower: &str,
) -> Option<(usize, usize, String)> {
    let is_past = match aux_lower {
        "was" | "were" => true,
        "is" | "are" => false,
        _ => return None,
    };
    let (subj_start, subj_raw) = extract_clause_subject(para_text, spans, aux_idx, false)?;
    let (_, part_end, _) = spans.get(aux_idx + 1).copied()?;
    let (prep_start, prep_end, prep) = spans.get(aux_idx + 2).copied()?;
    if !gap_is_plain_spaces(para_text, part_end, prep_start) || !prep.eq_ignore_ascii_case("by") {
        return None;
    }
    let (agent_end, agent_raw) = extract_agent_phrase(para_text, spans, aux_idx + 3, false)?;
    if is_false_agent(para_text, prep_end, agent_raw, false) {
        return None;
    }

    let (active_subject, agent_plural_or_first) = en_agent_to_subject(agent_raw);
    let active_verb = conjugate_en_active(part_lower, is_past, agent_plural_or_first)?;
    let active_object = en_subject_to_object(subj_raw);

    let clause_upper = subj_raw.chars().next().is_some_and(char::is_uppercase);
    let formatted_subject = if clause_upper {
        capitalize_leading_if_lower(&active_subject)
    } else {
        active_subject
    };
    Some((
        subj_start,
        agent_end,
        format!("{formatted_subject} {active_verb} {active_object}"),
    ))
}

fn try_pt_active_rewrite(
    para_text: &str,
    spans: &[(usize, usize, &str)],
    aux_idx: usize,
    aux_lower: &str,
    part_lower: &str,
) -> Option<(usize, usize, String)> {
    let is_past = match aux_lower {
        "foi" | "foram" | "era" | "eram" => true,
        "é" | "são" => false,
        _ => return None,
    };
    let (subj_start, subj_raw) = extract_clause_subject(para_text, spans, aux_idx, true)?;
    let (_, part_end, _) = spans.get(aux_idx + 1).copied()?;
    let (prep_start, prep_end, prep) = spans.get(aux_idx + 2).copied()?;
    if !gap_is_plain_spaces(para_text, part_end, prep_start) {
        return None;
    }
    let prep_lower = prep.to_lowercase();
    let article = match prep_lower.as_str() {
        "por" => None,
        "pelo" => Some(("o", false)),
        "pela" => Some(("a", false)),
        "pelos" => Some(("os", true)),
        "pelas" => Some(("as", true)),
        _ => return None,
    };
    let (agent_end, agent_raw) = extract_agent_phrase(para_text, spans, aux_idx + 3, true)?;
    if is_false_agent(para_text, prep_end, agent_raw, true) {
        return None;
    }

    let agent_plural = article.is_some_and(|(_, pl)| pl)
        || matches!(agent_raw.to_lowercase().as_str(), "eles" | "elas");
    let active_verb = conjugate_pt_active(part_lower, is_past, agent_plural)?;
    let raw_subject = match article {
        Some((art, _)) => format!("{art} {agent_raw}"),
        None => agent_raw.to_owned(),
    };
    let clause_upper = subj_raw.chars().next().is_some_and(char::is_uppercase);
    let formatted_subject = if clause_upper {
        capitalize_leading_if_lower(&raw_subject)
    } else {
        raw_subject
    };
    let active_object = lowercase_subject_leader(subj_raw);
    Some((
        subj_start,
        agent_end,
        format!("{formatted_subject} {active_verb} {active_object}"),
    ))
}

fn extract_clause_subject<'a>(
    para_text: &'a str,
    spans: &[(usize, usize, &'a str)],
    aux_idx: usize,
    is_pt: bool,
) -> Option<(usize, &'a str)> {
    if aux_idx == 0 {
        return None;
    }
    let aux_start = spans.get(aux_idx)?.0;
    let boundary = para_text
        .get(..aux_start)?
        .char_indices()
        .rev()
        .find(|&(_, ch)| {
            matches!(
                ch,
                '.' | '!'
                    | '?'
                    | '…'
                    | '\n'
                    | ','
                    | ';'
                    | ':'
                    | '('
                    | ')'
                    | '—'
                    | '–'
                    | '"'
                    | '“'
                    | '”'
                    | '['
                    | ']'
            )
        })
        .map_or(0, |(idx, ch)| idx + ch.len_utf8());

    let mut subj_idx = spans.partition_point(|&(s, _, _)| s < boundary);
    let conjunctions = if is_pt {
        PT_CLAUSE_CONJUNCTIONS
    } else {
        EN_CLAUSE_CONJUNCTIONS
    };
    if let Some(&(_, _, first_w)) = spans.get(subj_idx)
        && subj_idx < aux_idx
        && conjunctions.contains(&first_w.to_lowercase().as_str())
    {
        subj_idx += 1;
    }
    if subj_idx >= aux_idx || aux_idx - subj_idx > 6 {
        return None;
    }
    if let Some(&(_, _, last_w)) = spans.get(aux_idx - 1)
        && matches!(
            last_w.to_lowercase().as_str(),
            "that" | "which" | "who" | "que" | "quem"
        )
    {
        return None;
    }
    let start = spans.get(subj_idx)?.0;
    let end = spans.get(aux_idx - 1)?.1;
    let slice = para_text.get(start..end)?.trim();
    if slice.is_empty() {
        return None;
    }
    Some((start, slice))
}

fn extract_agent_phrase<'a>(
    para_text: &'a str,
    spans: &[(usize, usize, &'a str)],
    start_idx: usize,
    is_pt: bool,
) -> Option<(usize, &'a str)> {
    let first = spans.get(start_idx)?;
    let prev_prep_end = spans.get(start_idx.checked_sub(1)?)?.1;
    if !gap_is_plain_spaces(para_text, prev_prep_end, first.0) {
        return None;
    }
    let mut end_idx = start_idx;
    let tail_stops: &[&str] = if is_pt {
        &[
            "em", "no", "na", "nos", "nas", "com", "para", "ontem", "hoje", "amanhã", "quando",
            "porque", "mas", "e",
        ]
    } else {
        &[
            "in",
            "on",
            "at",
            "for",
            "from",
            "with",
            "without",
            "during",
            "before",
            "after",
            "yesterday",
            "today",
            "tomorrow",
            "recently",
            "when",
            "because",
            "but",
            "and",
        ]
    };
    while end_idx + 1 < spans.len() && end_idx - start_idx < 4 {
        let prev_end = spans.get(end_idx)?.1;
        let &(next_start, _, next_word) = spans.get(end_idx + 1)?;
        if !gap_is_plain_spaces(para_text, prev_end, next_start) {
            break;
        }
        if tail_stops.contains(&next_word.to_lowercase().as_str()) {
            break;
        }
        end_idx += 1;
    }
    let start = first.0;
    let end = spans.get(end_idx)?.1;
    let phrase = para_text.get(start..end)?.trim();
    if phrase.is_empty() {
        return None;
    }
    Some((end, phrase))
}

fn is_false_agent(para_text: &str, prep_end: usize, agent_raw: &str, is_pt: bool) -> bool {
    let after_prep = para_text.get(prep_end..).unwrap_or("").trim_start();
    if after_prep
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
    {
        return true;
    }
    let Some(first_word) = agent_raw.split_whitespace().next() else {
        return true;
    };
    let lower = first_word.to_lowercase();
    if is_pt {
        PT_FALSE_AGENT_WORDS.contains(&lower.as_str())
            || lower.ends_with("ndo")
            || lower.ends_with("ar")
            || lower.ends_with("er")
            || lower.ends_with("ir")
    } else {
        EN_FALSE_AGENT_WORDS.contains(&lower.as_str()) || lower.ends_with("ing")
    }
}

fn en_agent_to_subject(agent: &str) -> (String, bool) {
    let lower = agent.to_lowercase();
    match lower.as_str() {
        "me" => ("I".to_owned(), true),
        "him" => ("he".to_owned(), false),
        "her" => ("she".to_owned(), false),
        "us" => ("we".to_owned(), true),
        "them" => ("they".to_owned(), true),
        "you" => ("you".to_owned(), true),
        _ => (agent.to_owned(), false),
    }
}

fn en_subject_to_object(subject: &str) -> String {
    match subject.to_lowercase().as_str() {
        "i" => "me".to_owned(),
        "he" => "him".to_owned(),
        "she" => "her".to_owned(),
        "we" => "us".to_owned(),
        "they" => "them".to_owned(),
        "you" => "you".to_owned(),
        _ => lowercase_subject_leader(subject),
    }
}

fn conjugate_en_active(part_lower: &str, is_past: bool, plural_or_first: bool) -> Option<String> {
    if let Some(entry) = EN_ACTIVE_VERBS.iter().find(|v| v.participle == part_lower) {
        let form = if is_past {
            entry.past
        } else if plural_or_first {
            entry.present_base
        } else {
            entry.present_3sg
        };
        return Some(form.to_owned());
    }
    let stem_ed = part_lower.strip_suffix("ed")?;
    if is_past {
        return Some(part_lower.to_owned());
    }
    let base = en_base_from_ed(part_lower, stem_ed);
    if plural_or_first {
        Some(base)
    } else {
        Some(en_third_person_singular(&base))
    }
}

fn en_base_from_ed(part_lower: &str, stem_ed: &str) -> String {
    if let Some(root) = part_lower.strip_suffix("ied")
        && !root.is_empty()
    {
        return format!("{root}y");
    }
    let bytes = stem_ed.as_bytes();
    if let (Some(&last), Some(&prev)) = (
        bytes.last(),
        bytes.len().checked_sub(2).and_then(|i| bytes.get(i)),
    ) && last.is_ascii_alphabetic()
        && last == prev
        && !matches!(last, b's' | b'l' | b'f' | b'z')
        && let Some(shortened) = stem_ed.get(..stem_ed.len() - 1)
    {
        return shortened.to_owned();
    }
    const KEEP_E_SUFFIXES: &[&str] = &[
        "at", "iz", "is", "ut", "id", "od", "ud", "ac", "ag", "ic", "os", "us", "as", "av", "ov",
        "ur", "ir", "ar", "ng", "typ", "not", "mov", "lov", "sav", "nam", "cod", "cit", "gat",
        "lat", "rat", "mat", "dat", "duc", "clud", "quir", "prov", "solv", "serv", "delet", "merg",
        "pars", "clos", "chang", "manag", "archiv", "enabl", "handl", "shar", "car",
    ];
    if KEEP_E_SUFFIXES.iter().any(|suf| stem_ed.ends_with(suf)) {
        return format!("{stem_ed}e");
    }
    stem_ed.to_owned()
}

fn en_third_person_singular(base: &str) -> String {
    if base.ends_with("sh")
        || base.ends_with("ch")
        || base.ends_with('s')
        || base.ends_with('x')
        || base.ends_with('z')
        || base.ends_with('o')
    {
        return format!("{base}es");
    }
    if let Some(prefix) = base.strip_suffix('y')
        && prefix
            .chars()
            .next_back()
            .is_some_and(|c| !matches!(c, 'a' | 'e' | 'i' | 'o' | 'u'))
    {
        return format!("{prefix}ies");
    }
    format!("{base}s")
}

fn conjugate_pt_active(part_lower: &str, is_past: bool, plural: bool) -> Option<String> {
    for entry in PT_ACTIVE_VERBS {
        if let Some(rest) = part_lower.strip_prefix(entry.stem)
            && matches!(rest, "o" | "a" | "os" | "as")
        {
            let form = match (is_past, plural) {
                (true, false) => entry.past_3sg,
                (true, true) => entry.past_3pl,
                (false, false) => entry.present_3sg,
                (false, true) => entry.present_3pl,
            };
            return Some(form.to_owned());
        }
    }
    for suf in ["ado", "ada", "ados", "adas"] {
        if let Some(stem) = part_lower.strip_suffix(suf)
            && !stem.is_empty()
        {
            return Some(match (is_past, plural) {
                (true, false) => format!("{stem}ou"),
                (true, true) => format!("{stem}aram"),
                (false, false) => format!("{stem}a"),
                (false, true) => format!("{stem}am"),
            });
        }
    }
    None
}

fn capitalize_leading_if_lower(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if first.is_lowercase() => first.to_uppercase().chain(chars).collect(),
        _ => text.to_owned(),
    }
}

fn lowercase_subject_leader(subject: &str) -> String {
    let Some(first_word) = subject.split_whitespace().next() else {
        return subject.to_owned();
    };
    if LOWERCASE_SUBJECT_LEADERS.contains(&first_word.to_lowercase().as_str()) {
        let mut chars = subject.chars();
        if let Some(first) = chars.next() {
            return first.to_lowercase().chain(chars).collect();
        }
    }
    subject.to_owned()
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
