use grammarcraft_core::{
    Audience, Context, Document, Formality, IgnoredIssueSet, PersonalDictionary, Purpose,
    StyleGuide, WritingGoals,
};

use crate::AnalysisEngine;

#[derive(Clone, Copy)]
struct BenchmarkCase {
    lang: &'static str,
    goals: WritingGoals,
    text: &'static str,
    expected: &'static [(&'static str, &'static str)],
}

#[derive(Default, Clone, Copy)]
struct EvalCounts {
    cases: usize,
    tp: usize,
    fp: usize,
    fn_count: usize,
}

impl EvalCounts {
    fn add(&mut self, other: Self) {
        self.cases += other.cases;
        self.tp += other.tp;
        self.fp += other.fp;
        self.fn_count += other.fn_count;
    }

    fn precision(self) -> f64 {
        if self.tp + self.fp == 0 {
            1.0
        } else {
            self.tp as f64 / (self.tp + self.fp) as f64
        }
    }

    fn recall(self) -> f64 {
        if self.tp + self.fn_count == 0 {
            1.0
        } else {
            self.tp as f64 / (self.tp + self.fn_count) as f64
        }
    }

    fn f05(self) -> f64 {
        let p = self.precision();
        let r = self.recall();
        let denom = 0.25 * p + r;
        if denom == 0.0 {
            0.0
        } else {
            (1.25 * p * r) / denom
        }
    }
}

fn default_goals() -> WritingGoals {
    WritingGoals::default()
}

fn formal_goals() -> WritingGoals {
    WritingGoals {
        formality: Formality::Formal,
        ..WritingGoals::default()
    }
}

fn creative_informal_goals() -> WritingGoals {
    WritingGoals {
        context: Context::Creative,
        formality: Formality::Informal,
        purpose: Purpose::Narrate,
        ..WritingGoals::default()
    }
}

fn academic_specialized_goals() -> WritingGoals {
    WritingGoals {
        audience: Audience::Specialized,
        context: Context::Academic,
        ..WritingGoals::default()
    }
}

fn evaluate_suite(cases: &[BenchmarkCase]) -> EvalCounts {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();
    let mut totals = EvalCounts::default();

    for case in cases {
        let mut doc = Document::new();
        doc.set_text(case.text).expect("valid benchmark text");
        let report = engine
            .analyze(&doc, Some(case.lang), case.goals, &dict, &ignored, &guide)
            .expect("benchmark analysis succeeds");

        let mut matched_actual = vec![false; report.issues.len()];
        let mut tp = 0usize;
        let mut fn_count = 0usize;

        for &(exp_rule, exp_excerpt) in case.expected {
            let found = report.issues.iter().enumerate().position(|(idx, issue)| {
                !matched_actual[idx]
                    && issue.rule_id == exp_rule
                    && issue.span.slice(case.text).ok() == Some(exp_excerpt)
            });
            match found {
                Some(idx) => {
                    matched_actual[idx] = true;
                    tp += 1;
                }
                None => {
                    fn_count += 1;
                    eprintln!(
                        "BENCHMARK FN [{}] expected ({exp_rule:?}, {exp_excerpt:?}) in {:?}",
                        case.lang, case.text
                    );
                }
            }
        }

        let mut fp = 0usize;
        for (idx, issue) in report.issues.iter().enumerate() {
            if !matched_actual[idx] {
                fp += 1;
                eprintln!(
                    "BENCHMARK FP [{}] unexpected ({:?}, {:?}) in {:?}",
                    case.lang,
                    issue.rule_id,
                    issue.span.slice(case.text).ok(),
                    case.text
                );
            }
        }

        totals.add(EvalCounts {
            cases: 1,
            tp,
            fp,
            fn_count,
        });
    }

    totals
}

#[test]
fn clean_room_gec_and_clarity_precision_recall_f05_benchmark() {
    let cases = [
        // ---- English: positive ----
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "Teh quick update ships today.",
            expected: &[("proof.spelling", "Teh")],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "Their is a faster fix.",
            expected: &[("contextual.confusable", "Their")],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "This tool is better then the old one.",
            expected: &[("contextual.confusable", "then")],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "We fixed ( the spacing ),today.",
            expected: &[
                ("proof.bracket_spacing", "( "),
                ("proof.bracket_spacing", " )"),
                ("proof.missing_space", ","),
            ],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "She wrote \"open quote only.",
            expected: &[("proof.unbalanced_quote", "\"")],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "We finished early, however, the release waits.",
            expected: &[("grammar.comma_splice", ", however, ")],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "The list of files are ready with less bugs.",
            expected: &[
                ("grammar.subject_verb_agreement", "are"),
                ("grammar.less_vs_fewer", "less"),
            ],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "We should make a decision now.",
            expected: &[("clarity.nominalization", "make a decision")],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "Let us do an analysis before we make use of it.",
            expected: &[
                ("clarity.vague_verb", "do an analysis"),
                ("clarity.vague_verb", "make use of"),
            ],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "That very good plan needs one very important change.",
            expected: &[
                ("style.weak_modifier", "very good"),
                ("style.weak_modifier", "very important"),
            ],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "The update was reviewed yesterday.",
            expected: &[("clarity.passive_voice", "was reviewed")],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "We shipped in order to help.",
            expected: &[("clarity.redundancy", "in order to")],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: formal_goals(),
            text: "We don't skip checks.",
            expected: &[("clarity.formality", "don't")],
        },
        // ---- English: negative / anti-false-positive ----
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "There is a faster fix better than before.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "We finished early; however, the list of errors is short with fewer steps.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "See https://example.com/a,b?x=(1 and `(open` on my 27\" screen :).",
            expected: &[],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "The door is red and the soft bed feels firm.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: creative_informal_goals(),
            text: "We don't skip very good character lines here.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: academic_specialized_goals(),
            text: "The code was reviewed carefully.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "The report was written by Alice.",
            expected: &[("clarity.passive_voice", "The report was written by Alice")],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "We dont know why. However the tests passed.",
            expected: &[
                ("proof.spelling", "dont"),
                ("grammar.missing_apostrophe", "dont"),
                ("grammar.conjunctive_adverb_comma", "However"),
            ],
        },
        BenchmarkCase {
            lang: "en-US",
            goals: default_goals(),
            text: "However fast we run, the thieves cant stays harmless.",
            expected: &[],
        },
        // ---- Portuguese (PT-BR): positive ----
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "Ficou cada vez mas claro a anos.",
            expected: &[
                ("contextual.confusable", "mas"),
                ("contextual.confusable", "a"),
            ],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "Ele chegou porque?",
            expected: &[("contextual.por_que", "porque")],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "À partir de hoje, houveram atrasos fazem 5 anos.",
            expected: &[
                ("grammar.pt_crase", "À partir"),
                ("grammar.pt_existential", "houveram"),
                ("grammar.pt_existential", "fazem"),
            ],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "Vamos fazer uma análise e fazer uso de dados reais.",
            expected: &[
                ("clarity.nominalization", "fazer uma análise"),
                ("clarity.vague_verb", "fazer uso de"),
            ],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "Esse plano muito bom traz um ganho muito importante.",
            expected: &[
                ("style.weak_modifier", "muito bom"),
                ("style.weak_modifier", "muito importante"),
            ],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "O texto foi escrito cedo com o intuito de ajudar.",
            expected: &[
                ("clarity.passive_voice", "foi escrito"),
                ("clarity.redundancy", "com o intuito de"),
            ],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: formal_goals(),
            text: "A gente vai pra reunião hoje.",
            expected: &[("clarity.formality", "pra")],
        },
        // ---- Portuguese (PT-BR): negative / anti-false-positive ----
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "Ficou cada vez mais claro há anos e não sei o porquê.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "A partir de hoje houve progresso faz 5 anos à medida que trabalhamos lado a lado.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "O projeto está em bom estado hoje.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: creative_informal_goals(),
            text: "Conversamos pra alinhar um texto muito bom.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "O relatório foi escrito pela equipe.",
            expected: &[(
                "clarity.passive_voice",
                "O relatório foi escrito pela equipe",
            )],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "Deixe para mim fazer isso. Onde vai o arquivo?",
            expected: &[
                ("grammar.pt_pronoun_subject", "mim"),
                ("grammar.pt_onde_aonde", "Onde"),
            ],
        },
        BenchmarkCase {
            lang: "pt-BR",
            goals: default_goals(),
            text: "A gente vai trabalhar com bom humor a partir de hoje.",
            expected: &[],
        },
        // ---- Spanish (ES): positive ----
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "Haber si vamos por hay; ya ha echo una ves eso.",
            expected: &[
                ("contextual.confusable", "Haber"),
                ("contextual.confusable", "hay"),
                ("contextual.confusable", "echo"),
                ("contextual.confusable", "ves"),
            ],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "¿Porque no vienes?",
            expected: &[("contextual.confusable", "Porque")],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "Pienso de que hubieron cambios ayer.",
            expected: &[
                ("grammar.es_dequeismo", "de que"),
                ("grammar.es_existential", "hubieron"),
            ],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "Debemos hacer un análisis antes de tomar una decisión.",
            expected: &[
                ("clarity.vague_verb", "hacer un análisis"),
                ("clarity.vague_verb", "tomar una decisión"),
            ],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "Es un diseño muy bueno para un reto muy importante.",
            expected: &[
                ("style.weak_modifier", "muy bueno"),
                ("style.weak_modifier", "muy importante"),
            ],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: formal_goals(),
            text: "Vamos pa casa hoy.",
            expected: &[("clarity.formality", "pa")],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "Podemos llegar a una conclusión tras realizar una evaluación.",
            expected: &[
                ("clarity.nominalization", "llegar a una conclusión"),
                ("clarity.nominalization", "realizar una evaluación"),
            ],
        },
        // ---- Spanish (ES): negative / anti-false-positive ----
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "A ver si vamos por ahí; ya ha hecho una vez eso. ¿Por qué no?",
            expected: &[],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "Pienso que hubo muchos cambios cuando ellos hubieron terminado.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: creative_informal_goals(),
            text: "Quiero hablar pa revisar un relato muy bueno.",
            expected: &[],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "Contra más leo detrás mío, más dudas surgen.",
            expected: &[
                ("grammar.es_correlative", "Contra más"),
                ("grammar.es_possessive_adverb", "detrás mío"),
            ],
        },
        BenchmarkCase {
            lang: "es-ES",
            goals: default_goals(),
            text: "No hay nadie ahí fuera; no solo lee sino también escribe.",
            expected: &[],
        },
    ];

    let en_cases: Vec<_> = cases
        .iter()
        .copied()
        .filter(|c| c.lang == "en-US")
        .collect();
    let pt_cases: Vec<_> = cases
        .iter()
        .copied()
        .filter(|c| c.lang == "pt-BR")
        .collect();
    let es_cases: Vec<_> = cases
        .iter()
        .copied()
        .filter(|c| c.lang == "es-ES")
        .collect();

    let en = evaluate_suite(&en_cases);
    let pt = evaluate_suite(&pt_cases);
    let es = evaluate_suite(&es_cases);
    let mut overall = EvalCounts::default();
    overall.add(en);
    overall.add(pt);
    overall.add(es);

    println!(
        "\nGEC & Clarity Clean-Room Benchmark Results:\n\
         | Lang    | Cases | TP | FP | FN | Precision | Recall | F0.5   |\n\
         | en-US   | {:5} | {:2} | {:2} | {:2} | {:9.4} | {:6.4} | {:6.4} |\n\
         | pt-BR   | {:5} | {:2} | {:2} | {:2} | {:9.4} | {:6.4} | {:6.4} |\n\
         | es-ES   | {:5} | {:2} | {:2} | {:2} | {:9.4} | {:6.4} | {:6.4} |\n\
         | Overall | {:5} | {:2} | {:2} | {:2} | {:9.4} | {:6.4} | {:6.4} |",
        en.cases,
        en.tp,
        en.fp,
        en.fn_count,
        en.precision(),
        en.recall(),
        en.f05(),
        pt.cases,
        pt.tp,
        pt.fp,
        pt.fn_count,
        pt.precision(),
        pt.recall(),
        pt.f05(),
        es.cases,
        es.tp,
        es.fp,
        es.fn_count,
        es.precision(),
        es.recall(),
        es.f05(),
        overall.cases,
        overall.tp,
        overall.fp,
        overall.fn_count,
        overall.precision(),
        overall.recall(),
        overall.f05(),
    );

    assert!(overall.cases >= 35);
    assert_eq!(overall.fp, 0, "unexpected false positives in benchmark");
    assert_eq!(
        overall.fn_count, 0,
        "unexpected false negatives in benchmark"
    );
    assert!(
        overall.precision() >= 0.90,
        "precision {:.4} < 0.90",
        overall.precision()
    );
    assert!(
        overall.recall() >= 0.85,
        "recall {:.4} < 0.85",
        overall.recall()
    );
    assert!(overall.f05() >= 0.88, "F0.5 {:.4} < 0.88", overall.f05());
}
