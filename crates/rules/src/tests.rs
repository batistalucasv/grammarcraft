use grammarcraft_core::{
    Audience, Context, Document, IgnoredIssueKey, IgnoredIssueSet, IssueCategory,
    PersonalDictionary, StyleGuide, StyleRule, StyleRuleKind, ToneSignalKind, WritingGoals,
};

use crate::{AnalysisEngine, validate_style_rule};

#[test]
fn detects_english_spelling_redundancy_and_passive_voice() {
    let mut doc = Document::new();
    doc.set_text("Teh report was reviewed in order to finish.")
        .expect("valid");
    let mut engine = AnalysisEngine::new();
    let report = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )
        .expect("analysis succeeds");

    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "proof.spelling" && i.span.slice(doc.text()).ok() == Some("Teh"))
    );
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.passive_voice")
    );
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.redundancy"
                && i.replacements.first().map(|r| r.text.as_str()) == Some("to"))
    );
    assert!(report.score.score < 100);
    assert!(report.readability.reading_minutes > 0.0);
}

#[test]
fn academic_specialized_goals_suppress_passive_voice_and_invalidate_cache() {
    let mut doc = Document::new();
    doc.set_text("The sample was reviewed carefully.")
        .expect("valid");
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    let default_report = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    assert_eq!(engine.cache_misses(), 1);
    assert!(
        default_report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.passive_voice")
    );

    let _ = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    assert_eq!(engine.cache_hits(), 1);

    let academic_goals = WritingGoals {
        audience: Audience::Specialized,
        context: Context::Academic,
        ..WritingGoals::default()
    };
    let academic_report = engine
        .analyze(&doc, Some("en-US"), academic_goals, &dict, &ignored, &guide)
        .expect("valid");
    assert_eq!(engine.cache_misses(), 2);
    assert!(
        !academic_report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.passive_voice")
    );
}

#[test]
fn portuguese_redundancy_passive_and_repetition_work() {
    let mut doc = Document::new();
    doc.set_text("O documento foi revisado com o intuito de melhorar texto com texto claro.")
        .expect("valid");
    let mut engine = AnalysisEngine::new();
    let report = engine
        .analyze(
            &doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )
        .expect("valid");

    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.redundancy"
                && i.replacements.first().map(|r| r.text.as_str()) == Some("para"))
    );
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.passive_voice")
    );
    assert!(report.issues.iter().any(
        |i| i.rule_id == "style.repetition" && i.category == IssueCategory::StyleAndVocabulary
    ));
}

#[test]
fn personal_dictionary_and_ignored_set_stay_document_scoped() {
    let mut doc = Document::new();
    doc.set_text("Xylophonia is in order to help.")
        .expect("valid");
    let mut engine = AnalysisEngine::new();
    let mut dict = PersonalDictionary::new();
    dict.add("Xylophonia").expect("valid word");

    let mut ignored = IgnoredIssueSet::new();
    let key = IgnoredIssueKey::new("clarity.redundancy", 14, "in order to").expect("valid key");
    ignored.ignore(key).expect("ignored");

    let report = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &StyleGuide::new(),
        )
        .expect("valid");
    assert!(!report.issues.iter().any(|i| i.rule_id == "proof.spelling"));
    assert!(
        !report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.redundancy")
    );
}

#[test]
fn contextual_english_rules_catch_errors_without_false_positives() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    let mut bad = Document::new();
    bad.set_text("Their is a way better then that, and your welcome.")
        .expect("valid");
    let report = engine
        .analyze(
            &bad,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    let contextual: Vec<_> = report
        .issues
        .iter()
        .filter(|i| i.rule_id == "contextual.confusable")
        .collect();
    assert_eq!(contextual.len(), 3, "got {contextual:?}");

    let mut good = Document::new();
    good.set_text("There is a way better than that, and you're welcome.")
        .expect("valid");
    let clean = engine
        .analyze(
            &good,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    assert!(
        !clean
            .issues
            .iter()
            .any(|i| i.rule_id.starts_with("contextual.")),
        "unexpected contextual issue in clean text: {:?}",
        clean.issues
    );
}

#[test]
fn contextual_portuguese_rules_catch_paronyms_without_false_positives() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    let mut bad = Document::new();
    bad.set_text("Ele chegou a anos com mal humor e perguntou porque?")
        .expect("valid");
    let report = engine
        .analyze(
            &bad,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "contextual.confusable"
                && i.replacements.first().map(|r| r.text.as_str()) == Some("há"))
    );
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "contextual.confusable"
                && i.replacements.first().map(|r| r.text.as_str()) == Some("mau"))
    );
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "contextual.por_que"
                && i.replacements.first().map(|r| r.text.as_str()) == Some("por quê"))
    );

    let mut good = Document::new();
    good.set_text("Ele chegou há anos com mau humor e explicou o porquê.")
        .expect("valid");
    let clean = engine
        .analyze(
            &good,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    assert!(
        !clean
            .issues
            .iter()
            .any(|i| i.rule_id.starts_with("contextual.")),
        "unexpected contextual issue: {:?}",
        clean.issues
    );
}

#[test]
fn contextual_spanish_rules_catch_errors_without_false_positives() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    let mut bad = Document::new();
    bad.set_text(
        "Haber si vamos por hay; ya ha echo una ves eso, ojalá halla paz sino vienes. ¿Porque no?",
    )
    .expect("valid");
    let report = engine
        .analyze(
            &bad,
            Some("es-ES"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    let replacements: Vec<&str> = report
        .issues
        .iter()
        .filter(|i| i.rule_id == "contextual.confusable")
        .filter_map(|i| i.replacements.first().map(|r| r.text.as_str()))
        .collect();
    assert!(replacements.contains(&"A ver"), "got {replacements:?}");
    assert!(replacements.contains(&"ahí"), "got {replacements:?}");
    assert!(replacements.contains(&"hecho"), "got {replacements:?}");
    assert!(replacements.contains(&"vez"), "got {replacements:?}");
    assert!(replacements.contains(&"haya"), "got {replacements:?}");
    assert!(replacements.contains(&"si no"), "got {replacements:?}");
    assert!(replacements.contains(&"Por qué"), "got {replacements:?}");

    let mut good = Document::new();
    good.set_text(
        "A ver si vamos por ahí; ya ha hecho una vez eso, espero que haya paz si no vienes y va a haber fiesta; lo echo de menos. ¿Por qué no?",
    )
    .expect("valid");
    let clean = engine
        .analyze(
            &good,
            Some("es-ES"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    assert!(
        !clean
            .issues
            .iter()
            .any(|i| i.rule_id.starts_with("contextual.")),
        "unexpected Spanish contextual issue in clean text: {:?}",
        clean.issues
    );
}

#[test]
fn regional_variant_mix_is_flagged_in_english_and_portuguese() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    let mut en_doc = Document::new();
    en_doc
        .set_text("The color and the colour must match.")
        .expect("valid");
    let en_report = engine
        .analyze(
            &en_doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    assert!(
        en_report
            .issues
            .iter()
            .any(|i| i.rule_id == "variants.en_us"
                && i.replacements.first().map(|r| r.text.as_str()) == Some("color"))
    );

    let mut pt_doc = Document::new();
    pt_doc
        .set_text("O facto foi um ótimo projeto para a equipa.")
        .expect("valid");
    let pt_report = engine
        .analyze(
            &pt_doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("valid");
    assert!(
        pt_report
            .issues
            .iter()
            .any(|i| i.rule_id == "variants.pt_br"
                && i.replacements.first().map(|r| r.text.as_str()) == Some("fato"))
    );
}

#[test]
fn style_guide_rules_evaluate_and_reject_invalid_regex() {
    let invalid = StyleRule::new(
        "bad-regex",
        StyleRuleKind::PatternRule {
            pattern: "[unclosed".into(),
            replacement: None,
            rationale: "broken".into(),
        },
    )
    .expect("syntactic fields valid");
    assert!(validate_style_rule(&invalid).is_err());

    let mut guide = StyleGuide::new();
    guide
        .add_rule(
            StyleRule::new(
                "prefer-use",
                StyleRuleKind::PreferredTerm {
                    discouraged: "utilize".into(),
                    preferred: "use".into(),
                    rationale: "Prefer plain wording.".into(),
                },
            )
            .expect("valid"),
        )
        .expect("added");
    guide
        .add_rule(
            StyleRule::new(
                "brand-case",
                StyleRuleKind::BrandCasing {
                    exact: "GrammarCraft".into(),
                    rationale: "Use official capitalization.".into(),
                },
            )
            .expect("valid"),
        )
        .expect("added");

    let mut doc = Document::new();
    doc.set_text("Teams utilize grammarcraft daily.")
        .expect("valid");
    let mut engine = AnalysisEngine::new();
    let report = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &guide,
        )
        .expect("valid");

    let style_issues: Vec<_> = report
        .issues
        .iter()
        .filter(|i| i.category == IssueCategory::StyleGuide)
        .collect();
    assert_eq!(style_issues.len(), 2, "got {style_issues:?}");
}

#[test]
fn tone_profile_anchors_evidence_spans() {
    let mut doc = Document::new();
    doc.set_text("Please review this urgent request immediately!")
        .expect("valid");
    let mut engine = AnalysisEngine::new();
    let report = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )
        .expect("valid");

    assert!(!report.tone.dominant.is_empty());
    let top = &report.tone.dominant[0];
    assert_eq!(top.kind, ToneSignalKind::Urgent);
    assert!(!top.evidence_spans.is_empty());
    for span in &top.evidence_spans {
        assert!(span.slice(doc.text()).is_ok());
    }
}

#[test]
fn formality_and_inclusive_language_respect_goals_and_avoid_false_positives() {
    use grammarcraft_core::Formality;

    let mut doc = Document::new();
    doc.set_text("We don't allow the chairman to rely on humanity or a manual blacklist.")
        .expect("valid");
    let mut engine = AnalysisEngine::new();

    let default_report = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )
        .expect("valid");
    assert!(
        !default_report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.formality" || i.rule_id == "style.inclusive"),
        "expected neutral opt-out defaults to skip formal contractions and inclusive rules"
    );

    let formal_inclusive = WritingGoals {
        formality: Formality::Formal,
        inclusive_language: true,
        ..WritingGoals::default()
    };
    let report = engine
        .analyze(
            &doc,
            Some("en-US"),
            formal_inclusive,
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )
        .expect("valid");
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.formality"
                && i.replacements.first().map(|r| r.text.as_str()) == Some("do not"))
    );
    let inclusive_hits: Vec<_> = report
        .issues
        .iter()
        .filter(|i| i.rule_id == "style.inclusive")
        .collect();
    assert_eq!(inclusive_hits.len(), 2, "got {inclusive_hits:?}");
}

#[test]
fn local_similarity_detects_overlapping_passages_deterministically() {
    use crate::{LocalCorpusDoc, check_local_similarity};

    let doc_text = "Clean-room verification prevents license contamination across open source crates. Completely original closing remark.";
    let corpus = [
        LocalCorpusDoc {
            source_name: "policy.md".to_owned(),
            text: "Clean-room verification prevents license contamination across open source crates in practice.".to_owned(),
        },
        LocalCorpusDoc {
            source_name: "unrelated.txt".to_owned(),
            text: "Astronomers measured distant galaxies using infrared spectroscopy.".to_owned(),
        },
    ];
    let report = check_local_similarity(doc_text, &corpus).expect("similarity check succeeds");
    assert_eq!(report.sources_scanned, 2);
    assert!(report.overall_percent > 0);
    assert_eq!(report.matches.len(), 1);
    assert_eq!(report.matches[0].source_name, "policy.md");
    assert!(report.matches[0].jaccard_percent >= 50);
    assert!(report.matches[0].span.slice(doc_text).is_ok());
}

#[test]
fn analysis_engine_integrates_upstream_ready_punctuation_and_spacing_rules() {
    let mut doc = Document::new();
    doc.set_text("Check ( this ),next.").expect("valid");
    let mut engine = AnalysisEngine::new();
    let report = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )
        .expect("analysis succeeds");

    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "proof.bracket_spacing")
    );
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.rule_id == "proof.missing_space")
    );
}

#[test]
fn deep_grammar_detects_en_pt_es_issues_and_avoids_false_positives() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    // EN: comma splice, agreement, less/fewer, nominalization
    let mut en_bad = Document::new();
    en_bad
        .set_text("We shipped, however, the list of errors are showing less bugs when we make a decision.")
        .expect("valid");
    let en_report = engine
        .analyze(
            &en_bad,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("en");
    for rule in [
        "grammar.comma_splice",
        "grammar.subject_verb_agreement",
        "grammar.less_vs_fewer",
        "clarity.nominalization",
    ] {
        assert!(
            en_report.issues.iter().any(|i| i.rule_id == rule),
            "missing `{rule}` in {:?}",
            en_report.issues
        );
    }

    let mut en_clean = Document::new();
    en_clean
        .set_text("We shipped; however, the list of errors is showing fewer bugs and less water.")
        .expect("valid");
    let en_clean_rep = engine
        .analyze(
            &en_clean,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("en clean");
    assert!(
        en_clean_rep
            .issues
            .iter()
            .all(|i| !i.rule_id.starts_with("grammar.")),
        "unexpected grammar false positive: {:?}",
        en_clean_rep.issues
    );

    // PT-BR: crase, existential haver/fazer, nominalization
    let mut pt_bad = Document::new();
    pt_bad
        .set_text(
            "À partir de hoje, houveram falhas fazem 5 anos a medida que vamos tomar uma decisão.",
        )
        .expect("valid");
    let pt_report = engine
        .analyze(
            &pt_bad,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("pt");
    assert!(
        pt_report
            .issues
            .iter()
            .any(|i| i.rule_id == "grammar.pt_crase")
    );
    assert!(
        pt_report
            .issues
            .iter()
            .filter(|i| i.rule_id == "grammar.pt_existential")
            .count()
            >= 2
    );
    assert!(
        pt_report
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.nominalization"
                && i.replacements.first().map(|r| r.text.as_str()) == Some("decidir"))
    );

    let mut pt_clean = Document::new();
    pt_clean
        .set_text(
            "A partir de hoje, houve avanços faz 5 anos à medida que trabalhamos lado a lado.",
        )
        .expect("valid");
    let pt_clean_rep = engine
        .analyze(
            &pt_clean,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("pt clean");
    assert!(
        pt_clean_rep
            .issues
            .iter()
            .all(|i| !i.rule_id.starts_with("grammar.")),
        "unexpected PT false positive: {:?}",
        pt_clean_rep.issues
    );

    // ES: dequeísmo and existential hubieron
    let mut es_bad = Document::new();
    es_bad
        .set_text("Pienso de que hubieron muchos cambios ayer.")
        .expect("valid");
    let es_report = engine
        .analyze(
            &es_bad,
            Some("es-ES"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("es");
    assert!(
        es_report
            .issues
            .iter()
            .any(|i| i.rule_id == "grammar.es_dequeismo")
    );
    assert!(
        es_report
            .issues
            .iter()
            .any(|i| i.rule_id == "grammar.es_existential")
    );

    let mut es_clean = Document::new();
    es_clean
        .set_text("Pienso que hubo muchos cambios cuando ellos hubieron terminado.")
        .expect("valid");
    let es_clean_rep = engine
        .analyze(
            &es_clean,
            Some("es-ES"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("es clean");
    assert!(
        es_clean_rep
            .issues
            .iter()
            .all(|i| !i.rule_id.starts_with("grammar.")),
        "unexpected ES false positive: {:?}",
        es_clean_rep.issues
    );
}

#[test]
fn monotonous_rhythm_triggers_at_three_sentences_and_relaxes_for_technical_specialized() {
    let mut doc = Document::new();
    doc.set_text(
        "We built the parser quickly. We tested the cache today. We verified every rule clearly.",
    )
    .expect("valid");
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    let default_rep = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("default");
    assert!(
        default_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.monotonous_rhythm")
    );

    let tech_goals = WritingGoals {
        audience: Audience::Specialized,
        context: Context::Technical,
        ..WritingGoals::default()
    };
    let tech_rep = engine
        .analyze(&doc, Some("en-US"), tech_goals, &dict, &ignored, &guide)
        .expect("tech");
    assert!(
        tech_rep
            .issues
            .iter()
            .all(|i| i.rule_id != "clarity.monotonous_rhythm"),
        "expected 3 parallel technical sentences to pass when threshold is 4"
    );
}

#[test]
fn craft_text_uax14_and_uax29_preserve_emoji_graphemes_and_unicode_breaks() {
    use crate::segmentation::{
        grapheme_boundaries, line_break_opportunities, snap_to_grapheme_boundary,
    };

    // Emoji ZWJ sequence + combining mark + country flag remain unbroken UAX #29 clusters.
    let sample = "e\u{0301} 👩🏽‍🔬 🇧🇷";
    let bounds = grapheme_boundaries(sample, 0..sample.len());
    let e_end = "e\u{0301}".len();
    assert!(bounds.contains(&e_end));
    // Any byte offset inside the combining sequence or multi-codepoint emoji snaps to its cluster start.
    assert_eq!(snap_to_grapheme_boundary(sample, 1), 0);
    let scientist_start = sample.find("👩🏽‍🔬").expect("emoji present");
    assert_eq!(
        snap_to_grapheme_boundary(sample, scientist_start + 4),
        scientist_start
    );

    // UAX #14 mandatory breaks split Unicode U+2029 paragraph separator cleanly in AnalysisEngine.
    let breaks = line_break_opportunities("First paragraph.\u{2029}Teh typo.", Some("en-US"));
    assert!(
        breaks
            .iter()
            .any(|b| b.mandatory && b.offset < breaks.last().map_or(0, |l| l.offset))
    );

    let mut doc = Document::new();
    doc.set_text("First paragraph.\u{2029}Teh typo.")
        .expect("valid");
    let mut engine = AnalysisEngine::new();
    let rep = engine
        .analyze(
            &doc,
            Some("en-US"),
            WritingGoals::default(),
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )
        .expect("analysis succeeds");
    assert!(
        rep.issues
            .iter()
            .any(|i| i.rule_id == "proof.spelling" && i.span.slice(doc.text()).ok() == Some("Teh"))
    );
}

#[test]
fn vague_verbs_weak_modifiers_and_four_axis_goals_modulate_rules() {
    use grammarcraft_core::{Formality, Purpose, Severity};

    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    // Expanded clarity.vague_verb & style.weak_modifier across EN / PT-BR / ES.
    for (lang, text, expected_rules) in [
        (
            "en-US",
            "We must do an analysis and make use of a very good model.",
            vec!["clarity.vague_verb", "style.weak_modifier"],
        ),
        (
            "pt-BR",
            "Devemos fazer uso de um método muito bom.",
            vec!["clarity.vague_verb", "style.weak_modifier"],
        ),
        (
            "es-ES",
            "Podemos hacer un análisis de un cambio muy bueno.",
            vec!["clarity.vague_verb", "style.weak_modifier"],
        ),
    ] {
        let mut doc = Document::new();
        doc.set_text(text).expect("valid");
        let rep = engine
            .analyze(
                &doc,
                Some(lang),
                WritingGoals::default(),
                &dict,
                &ignored,
                &guide,
            )
            .expect("analysis succeeds");
        for rule in expected_rules {
            assert!(
                rep.issues.iter().any(|i| i.rule_id == rule),
                "expected `{rule}` for `{lang}` in {:?}",
                rep.issues
            );
        }
    }

    // 1. Audience::TechnicalExecutive tightens long sentence threshold to 25 words and elevates conciseness severity.
    let mut long_doc = Document::new();
    long_doc
        .set_text(
            "We should do an analysis across all twenty-seven plain ordinary English words carefully written in one clear executive status update for busy engineering leadership today without stopping.",
        )
        .expect("valid");
    let general_long = engine
        .analyze(
            &long_doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("general");
    assert!(
        !general_long
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.long_sentence"),
        "26 words should pass default 30-word limit"
    );
    let exec_goals = WritingGoals {
        audience: Audience::TechnicalExecutive,
        ..WritingGoals::default()
    };
    let exec_long = engine
        .analyze(
            &long_doc,
            Some("en-US"),
            exec_goals,
            &dict,
            &ignored,
            &guide,
        )
        .expect("exec");
    assert!(
        exec_long
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.long_sentence"),
        "TechnicalExecutive tightens threshold to 25 words"
    );
    assert!(
        exec_long
            .issues
            .iter()
            .any(|i| { i.rule_id == "clarity.vague_verb" && i.severity == Severity::Warning })
    );

    // 2. Context::Creative + Purpose::Narrate suppress weak_modifier & monotonous_rhythm and relax informalities.
    let mut narrative = Document::new();
    narrative
        .set_text("We don't stop. We keep moving. We tell very good stories.")
        .expect("valid");
    let creative_goals = WritingGoals {
        context: Context::Creative,
        purpose: Purpose::Narrate,
        formality: Formality::Informal,
        ..WritingGoals::default()
    };
    let creative_rep = engine
        .analyze(
            &narrative,
            Some("en-US"),
            creative_goals,
            &dict,
            &ignored,
            &guide,
        )
        .expect("creative");
    assert!(!creative_rep.issues.iter().any(|i| {
        matches!(
            i.rule_id.as_str(),
            "style.weak_modifier" | "clarity.monotonous_rhythm" | "clarity.formality"
        )
    }));

    // 3. Context::Academic / Corporate enforces formality even at Formality::Neutral.
    let mut corp_doc = Document::new();
    corp_doc.set_text("We don't ship yet.").expect("valid");
    let corp_rep = engine
        .analyze(
            &corp_doc,
            Some("en-US"),
            WritingGoals {
                context: Context::Corporate,
                ..WritingGoals::default()
            },
            &dict,
            &ignored,
            &guide,
        )
        .expect("corporate");
    assert!(
        corp_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.formality")
    );

    // 4. Purpose::Persuade elevates vague_verb, weak_modifier, and passive_voice to Severity::Warning
    //    and enables passive-voice alerts even under Academic + Specialized.
    let mut persuade_doc = Document::new();
    persuade_doc
        .set_text("The product was tested before we do an analysis of a very good offer.")
        .expect("valid");
    let persuade_rep = engine
        .analyze(
            &persuade_doc,
            Some("en-US"),
            WritingGoals {
                audience: Audience::Specialized,
                context: Context::Academic,
                purpose: Purpose::Persuade,
                ..WritingGoals::default()
            },
            &dict,
            &ignored,
            &guide,
        )
        .expect("persuade");
    for rule in [
        "clarity.passive_voice",
        "clarity.vague_verb",
        "style.weak_modifier",
    ] {
        assert!(
            persuade_rep
                .issues
                .iter()
                .any(|i| i.rule_id == rule && i.severity == Severity::Warning),
            "expected `{rule}` at Warning for Purpose::Persuade in {:?}",
            persuade_rep.issues
        );
    }
}

#[test]
fn deep_grammar_article_modal_apostrophe_and_adverb_guards() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    // Indefinite articles + phonetic exceptions.
    let mut good_articles = Document::new();
    good_articles
        .set_text("Wait an hour at a university for a European partner on a one-time visit.")
        .expect("valid");
    let good_rep = engine
        .analyze(
            &good_articles,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        !good_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "grammar.indefinite_article"),
        "phonetic exceptions must not trigger: {:?}",
        good_rep.issues
    );

    let mut bad_articles = Document::new();
    bad_articles
        .set_text("Wait a hour at an university for an European partner.")
        .expect("valid");
    let bad_rep = engine
        .analyze(
            &bad_articles,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    let art_count = bad_rep
        .issues
        .iter()
        .filter(|i| i.rule_id == "grammar.indefinite_article")
        .count();
    assert_eq!(
        art_count, 3,
        "expected 3 article issues: {:?}",
        bad_rep.issues
    );

    // Modal + past, could of, double comparative, double negative, apostrophes, conjunctive adverb comma.
    let mut bad_en = Document::new();
    bad_en
        .set_text(
            "We should went early and could of helped. This is more better and we don't need no help. We dont think they cant fail. However the tests passed.",
        )
        .expect("valid");
    let bad_en_rep = engine
        .analyze(
            &bad_en,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    for rule in [
        "grammar.modal_verb_form",
        "grammar.double_comparative",
        "grammar.double_negative",
        "grammar.missing_apostrophe",
        "grammar.conjunctive_adverb_comma",
    ] {
        assert!(
            bad_en_rep.issues.iter().any(|i| i.rule_id == rule),
            "expected `{rule}` in {:?}",
            bad_en_rep.issues
        );
    }
    assert!(bad_en_rep.issues.iter().any(|i| {
        i.rule_id == "grammar.conjunctive_adverb_comma"
            && i.replacements.first().map(|r| r.text.as_str()) == Some("However,")
    }));

    // Anti-false-positive guards.
    let mut guard_en = Document::new();
    guard_en
        .set_text(
            "Of course we could, of course, use more water. The thieves cant and his wont puzzled us. However fast we run, tests pass.",
        )
        .expect("valid");
    let guard_rep = engine
        .analyze(
            &guard_en,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    for rule in [
        "grammar.modal_verb_form",
        "grammar.double_comparative",
        "grammar.missing_apostrophe",
        "grammar.conjunctive_adverb_comma",
    ] {
        assert!(
            !guard_rep.issues.iter().any(|i| i.rule_id == rule),
            "unexpected `{rule}` false positive in {:?}",
            guard_rep.issues
        );
    }
}

#[test]
fn portuguese_and_spanish_mechanics_and_punctuation_rules() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    let mut pt_doc = Document::new();
    pt_doc
        .set_text(
            "Deixe para mim fazer o ajuste a nível de sistema. Onde vai o arquivo? Estou meia cansada e menas feliz porque devem haver soluções.",
        )
        .expect("valid");
    let pt_rep = engine
        .analyze(
            &pt_doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    for rule in [
        "grammar.pt_pronoun_subject",
        "grammar.pt_crase",
        "grammar.pt_onde_aonde",
        "grammar.pt_adverb_agreement",
        "grammar.pt_existential",
    ] {
        assert!(
            pt_rep.issues.iter().any(|i| i.rule_id == rule),
            "expected PT-BR rule `{rule}` in {:?}",
            pt_rep.issues
        );
    }

    let mut es_doc = Document::new();
    es_doc
        .set_text("En base a los datos, contra más leo detrás mío, pueden haber dudas.")
        .expect("valid");
    let es_rep = engine
        .analyze(
            &es_doc,
            Some("es-ES"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    for rule in [
        "grammar.es_preposition_phrase",
        "grammar.es_correlative",
        "grammar.es_possessive_adverb",
        "grammar.es_existential",
    ] {
        assert!(
            es_rep.issues.iter().any(|i| i.rule_id == rule),
            "expected ES rule `{rule}` in {:?}",
            es_rep.issues
        );
    }

    let mut punct_bad = Document::new();
    punct_bad
        .set_text("Check {value and  space , here.")
        .expect("valid");
    let punct_bad_rep = engine
        .analyze(
            &punct_bad,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    for rule in [
        "proof.unbalanced_delimiter",
        "proof.double_space",
        "proof.space_before_punctuation",
    ] {
        assert!(
            punct_bad_rep.issues.iter().any(|i| i.rule_id == rule),
            "expected `{rule}` in {:?}",
            punct_bad_rep.issues
        );
    }

    let mut punct_ok = Document::new();
    punct_ok
        .set_text("Use 1,000 items... and {ok}.")
        .expect("valid");
    let punct_ok_rep = engine
        .analyze(
            &punct_ok,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    for rule in [
        "proof.unbalanced_delimiter",
        "proof.double_space",
        "proof.space_before_punctuation",
    ] {
        assert!(
            !punct_ok_rep.issues.iter().any(|i| i.rule_id == rule),
            "unexpected `{rule}` in {:?}",
            punct_ok_rep.issues
        );
    }
}

#[test]
fn clarity_passive_active_rewrites_and_tone_shifts() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    // Wordiness, weak modifier, hedging filler overuse, and EN passive -> active rewrites.
    let mut en_doc = Document::new();
    en_doc
        .set_text(
            "Actually, basically, literally, honestly we need a very big fix due to the fact that we work in order to ship. The report was written by Alice. I was helped by her. The letter is written by me.",
        )
        .expect("valid");
    let en_rep = engine
        .analyze(
            &en_doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(en_rep.issues.iter().any(|i| {
        i.rule_id == "clarity.redundancy"
            && i.replacements.first().map(|r| r.text.as_str()) == Some("because")
    }));
    assert!(en_rep.issues.iter().any(|i| {
        i.rule_id == "style.weak_modifier"
            && i.replacements.first().map(|r| r.text.as_str()) == Some("huge")
    }));
    assert!(
        en_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "style.hedging_filler")
    );
    let active_repls: Vec<&str> = en_rep
        .issues
        .iter()
        .filter(|i| i.rule_id == "clarity.passive_voice")
        .filter_map(|i| i.replacements.first().map(|r| r.text.as_str()))
        .collect();
    assert!(
        active_repls.contains(&"Alice wrote the report")
            && active_repls.contains(&"She helped me")
            && active_repls.contains(&"I write the letter"),
        "expected EN active voice rewrites, got {active_repls:?}"
    );

    // PT-BR wordy phrase + passive -> active rewrites.
    let mut pt_doc = Document::new();
    pt_doc
        .set_text(
            "Trabalhamos a fim de que melhore. O relatório foi escrito pela equipe. Os testes foram criados pelos engenheiros.",
        )
        .expect("valid");
    let pt_rep = engine
        .analyze(
            &pt_doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(pt_rep.issues.iter().any(|i| {
        i.rule_id == "clarity.redundancy"
            && i.replacements.first().map(|r| r.text.as_str()) == Some("para que")
    }));
    let pt_active: Vec<&str> = pt_rep
        .issues
        .iter()
        .filter(|i| i.rule_id == "clarity.passive_voice")
        .filter_map(|i| i.replacements.first().map(|r| r.text.as_str()))
        .collect();
    assert!(
        pt_active.contains(&"A equipe escreveu o relatório")
            && pt_active.contains(&"Os engenheiros criaram os testes"),
        "expected PT-BR active voice rewrites, got {pt_active:?}"
    );

    // Agentless passive and false-agent guards must NOT emit active rewrites.
    let mut guards = Document::new();
    guards
        .set_text(
            "The update was reviewed yesterday. The report was written by tomorrow. The notice was sent by email.",
        )
        .expect("valid");
    let guard_rep = engine
        .analyze(
            &guards,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    let passives: Vec<_> = guard_rep
        .issues
        .iter()
        .filter(|i| i.rule_id == "clarity.passive_voice")
        .collect();
    assert_eq!(passives.len(), 3);
    assert!(
        passives.iter().all(|i| i.replacements.is_empty()),
        "agentless and false-agent passives must keep empty replacements: {passives:?}"
    );

    // ES wordy phrase rewrite.
    let mut es_doc = Document::new();
    es_doc
        .set_text("Trabajamos con el fin de ayudar.")
        .expect("valid");
    let es_rep = engine
        .analyze(
            &es_doc,
            Some("es-ES"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(es_rep.issues.iter().any(|i| {
        i.rule_id == "clarity.redundancy"
            && i.replacements.first().map(|r| r.text.as_str()) == Some("para")
    }));

    // Cross-paragraph register/tone shift detection.
    let mut tone_doc = Document::new();
    tone_doc
        .set_text(
            "Furthermore, therefore we comply accordingly.\n\nHey guys, gonna ship cool stuff!!",
        )
        .expect("valid");
    let tone_rep = engine
        .analyze(
            &tone_doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        tone_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "tone.formality_shift"),
        "expected cross-paragraph tone shift in {:?}",
        tone_rep.issues
    );
}

#[test]
fn contextual_paronyms_and_regional_variants() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    // EN contextual paronyms + anti-FP.
    let mut en_bad = Document::new();
    en_bad
        .set_text("The affect is worse then expected, so don't loose focus.")
        .expect("valid");
    let en_bad_rep = engine
        .analyze(
            &en_bad,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    let en_repls: Vec<&str> = en_bad_rep
        .issues
        .iter()
        .filter(|i| i.rule_id == "contextual.confusable")
        .filter_map(|i| i.replacements.first().map(|r| r.text.as_str()))
        .collect();
    assert!(
        en_repls.contains(&"effect") && en_repls.contains(&"than") && en_repls.contains(&"lose"),
        "expected EN paronym replacements, got {en_repls:?}"
    );

    let mut en_ok = Document::new();
    en_ok
        .set_text("We affect the outcome and then tighten loose screws.")
        .expect("valid");
    let en_ok_rep = engine
        .analyze(
            &en_ok,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        !en_ok_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "contextual.confusable"),
        "unexpected EN paronym false positive: {:?}",
        en_ok_rep.issues
    );

    // PT-BR contextual paronyms + anti-FP.
    let mut pt_bad = Document::new();
    pt_bad
        .set_text("Agente vai trabalhar com mal humor há partir de hoje.")
        .expect("valid");
    let pt_bad_rep = engine
        .analyze(
            &pt_bad,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    let pt_repls: Vec<&str> = pt_bad_rep
        .issues
        .iter()
        .filter(|i| i.rule_id == "contextual.confusable")
        .filter_map(|i| i.replacements.first().map(|r| r.text.as_str()))
        .collect();
    assert!(
        pt_repls.contains(&"A gente") && pt_repls.contains(&"mau") && pt_repls.contains(&"a"),
        "expected PT-BR paronym replacements, got {pt_repls:?}"
    );

    let mut pt_ok = Document::new();
    pt_ok
        .set_text("A gente vai trabalhar com bom humor a partir de hoje.")
        .expect("valid");
    let pt_ok_rep = engine
        .analyze(
            &pt_ok,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        !pt_ok_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "contextual.confusable"),
        "unexpected PT-BR paronym false positive: {:?}",
        pt_ok_rep.issues
    );

    // ES contextual paronyms + anti-FP.
    let mut es_bad = Document::new();
    es_bad
        .set_text("No ahí nadie hay fuera; además no solo lee si no también escribe.")
        .expect("valid");
    let es_bad_rep = engine
        .analyze(
            &es_bad,
            Some("es-ES"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    let es_repls: Vec<&str> = es_bad_rep
        .issues
        .iter()
        .filter(|i| i.rule_id == "contextual.confusable")
        .filter_map(|i| i.replacements.first().map(|r| r.text.as_str()))
        .collect();
    assert!(
        es_repls.contains(&"hay") && es_repls.contains(&"ahí"),
        "expected ES paronym replacements, got {es_repls:?}"
    );

    let mut es_ok = Document::new();
    es_ok
        .set_text("No hay nadie ahí fuera; no solo lee sino también escribe.")
        .expect("valid");
    let es_ok_rep = engine
        .analyze(
            &es_ok,
            Some("es-ES"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        !es_ok_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "contextual.confusable"),
        "unexpected ES paronym false positive: {:?}",
        es_ok_rep.issues
    );

    // Regional variants (EN US/GB and PT BR/PT).
    let mut uk_in_us = Document::new();
    uk_in_us
        .set_text("The colour was organised cleanly.")
        .expect("valid");
    let uk_in_us_rep = engine
        .analyze(
            &uk_in_us,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        uk_in_us_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "variants.en_us")
    );

    let mut pt_in_br = Document::new();
    pt_in_br
        .set_text("A equipa enviou o ficheiro ao utilizador.")
        .expect("valid");
    let pt_in_br_rep = engine
        .analyze(
            &pt_in_br,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        pt_in_br_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "variants.pt_br")
    );
}

#[test]
fn overlapping_contextual_patterns_deduplicate_same_target_span() {
    let mut doc = Document::new();
    doc.set_text("Ficou cada vez mas claro a anos.")
        .expect("valid");
    let mut engine = AnalysisEngine::new();
    let report = engine
        .analyze(
            &doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::default(),
        )
        .expect("ok");

    let mas_findings: Vec<_> = report
        .issues
        .iter()
        .filter(|i| {
            i.rule_id == "contextual.confusable"
                && doc.text().get(i.span.start()..i.span.end()) == Some("mas")
        })
        .collect();
    assert_eq!(
        mas_findings.len(),
        1,
        "overlapping `cada vez mas` and `mas claro` must emit once: {mas_findings:?}"
    );
    assert_eq!(mas_findings[0].replacements[0].text, "mais");
}

#[test]
fn nominalization_and_es_redundancy_rules_suggest_direct_verbs() {
    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::default();

    let mut es_doc = Document::new();
    es_doc
        .set_text("Debemos llegar a una conclusión antes de salir hacia afuera.")
        .expect("valid");
    let es_rep = engine
        .analyze(
            &es_doc,
            Some("es-ES"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        es_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.nominalization" && i.replacements[0].text == "concluir"),
        "expected Spanish nominalization rewrite: {:?}",
        es_rep.issues
    );
    assert!(
        es_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.redundancy" && i.replacements[0].text == "salir"),
        "expected Spanish redundancy rewrite: {:?}",
        es_rep.issues
    );

    let mut pt_doc = Document::new();
    pt_doc
        .set_text("Vamos chegar a uma conclusão hoje.")
        .expect("valid");
    let pt_rep = engine
        .analyze(
            &pt_doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        pt_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "clarity.nominalization" && i.replacements[0].text == "concluir"),
        "expected Portuguese nominalization rewrite: {:?}",
        pt_rep.issues
    );
}

#[test]
fn spellcheck_catches_pt_en_es_typos_and_respects_personal_dictionary() {
    let mut engine = AnalysisEngine::new();
    let mut dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::default();

    let mut pt_doc = Document::new();
    pt_doc
        .set_text("Como nós estamos aqui fazendo oque?")
        .expect("valid");
    let pt_rep = engine
        .analyze(
            &pt_doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        pt_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "proof.spelling" && i.replacements[0].text == "o que"),
        "expected `oque` -> `o que`: {:?}",
        pt_rep.issues
    );

    let mut en_doc = Document::new();
    en_doc
        .set_text("This are vry unique and was write yesterday.")
        .expect("valid");
    let en_rep = engine
        .analyze(
            &en_doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        en_rep
            .issues
            .iter()
            .any(|i| i.rule_id == "proof.spelling" && i.replacements[0].text == "very"),
        "expected `vry` -> `very`: {:?}",
        en_rep.issues
    );
    assert!(
        en_rep.issues.iter().any(
            |i| i.rule_id == "grammar.en_participle" && i.replacements[0].text == "was written"
        ),
        "expected `was write` -> `was written`: {:?}",
        en_rep.issues
    );

    dict.add("vry").expect("add");
    let en_suppressed = engine
        .analyze(
            &en_doc,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        !en_suppressed
            .issues
            .iter()
            .any(|i| i.rule_id == "proof.spelling" && i.replacements[0].text == "very"),
        "personal dictionary must suppress custom term"
    );
}

#[test]
fn symspell_transposition_declarative_rules_and_fast_check_pipeline() {
    crate::declarative_rules::validate_all_builtin_rule_examples()
        .expect("all builtin declarative rules pass positive/negative self-tests");

    let mut engine = AnalysisEngine::new();
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::default();

    // SymSpell transposition (`estamso` -> `estamos`) + fast_only skipping clarity.
    let mut pt_doc = Document::new();
    pt_doc
        .set_text("Nós estamso aqui devido ao fato de que faz tempo.")
        .expect("valid");
    let full = engine
        .analyze(
            &pt_doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    let fast = engine
        .analyze_fast(
            &pt_doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        fast.issues
            .iter()
            .any(|i| i.rule_id == "proof.spelling" && i.replacements[0].text == "estamos"),
        "expected SymSpell `estamso` -> `estamos`: {:?}",
        fast.issues
    );
    assert!(
        !fast
            .issues
            .iter()
            .any(|i| i.category == IssueCategory::ClarityAndConciseness),
        "fast mode must skip clarity/tone"
    );
    assert!(
        full.issues
            .iter()
            .any(|i| i.category == IssueCategory::ClarityAndConciseness),
        "full mode includes clarity"
    );

    // Sentence-level cache hits when editing only sentence 2 of 2.
    engine.clear_cache();
    let mut multi = Document::new();
    multi
        .set_text("This are clear. We should of tested.")
        .expect("ok");
    let first = engine
        .analyze_fast(
            &multi,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        first
            .issues
            .iter()
            .any(|i| i.rule_id == "rule.en.should_of" && i.replacements[0].text == "should have")
    );
    let misses_before = engine.cache_misses();
    multi
        .set_text("This are clear. They could of waited.")
        .expect("ok");
    let _ = engine
        .analyze_fast(
            &multi,
            Some("en-US"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("ok");
    assert!(
        engine.cache_hits() >= 1 && engine.cache_misses() == misses_before + 1,
        "sentence 1 must hit cache while only sentence 2 misses"
    );
}

#[test]
fn gector_edit_tags_align_and_reconstruct_pt_and_en_roundtrip() {
    use crate::edit_tags::{
        GectorEditTag, GectorTransform, apply_edit_passes, extract_edit_tags, score_edit_pair,
    };

    // Leading insertion ($START -> $APPEND_O), diacritic replacement, and suffix transform.
    let pt_res = extract_edit_tags("brasil nao tem errro", "O Brasil não tem erro.");
    assert!(pt_res.exact_match, "exact PT match failed: {pt_res:?}");
    assert_eq!(
        apply_edit_passes("brasil nao tem errro", &pt_res.passes),
        "O Brasil não tem erro."
    );
    assert_eq!(
        pt_res.passes[0].tags.first(),
        Some(&GectorEditTag::Append("O".to_owned()))
    );
    assert!(
        pt_res.passes[0]
            .tags
            .contains(&GectorEditTag::Transform(GectorTransform::CaseCapital))
    );

    // Deletion of duplicated token + apostrophe restoration + morphological suffix add.
    let en_res = extract_edit_tags(
        "we should of check the the book yesterday",
        "We should have checked the book yesterday.",
    );
    assert!(en_res.exact_match, "exact EN match failed: {en_res:?}");
    assert_eq!(
        apply_edit_passes("we should of check the the book yesterday", &en_res.passes),
        "We should have checked the book yesterday."
    );
    assert!(en_res.passes[0].tags.contains(&GectorEditTag::Delete));
    assert!(
        en_res.passes[0]
            .tags
            .contains(&GectorEditTag::Transform(GectorTransform::SuffixAddEd))
    );

    // Edit-span F0.5 scoring verifies exact vs partial hypotheses.
    let (tp_exact, fp_exact, fn_exact) = score_edit_pair(
        "We should of waited.",
        "We should have waited.",
        "We should have waited.",
    );
    assert_eq!((tp_exact, fp_exact, fn_exact), (1, 0, 0));

    let (tp_wrong, fp_wrong, fn_wrong) = score_edit_pair(
        "We should of waited.",
        "We might of waited.",
        "We should have waited.",
    );
    assert_eq!((tp_wrong, fp_wrong, fn_wrong), (0, 1, 1));
}

#[test]
fn synthetic_pipeline_produces_leak_free_splits_zero_roundtrip_failures_and_frozen_eval() {
    use std::collections::BTreeSet;

    use crate::synthetic::{
        CorruptionConfig, DatasetSplit, builtin_seed_sentences, evaluate_baseline_on_frozen,
        generate_synthetic_dataset,
    };

    let seeds = builtin_seed_sentences();
    let cfg = CorruptionConfig::default();
    let ds1 = generate_synthetic_dataset(&seeds, &cfg);
    let ds2 = generate_synthetic_dataset(&seeds, &cfg);

    assert_eq!(ds1.frozen_manifest_digest, ds2.frozen_manifest_digest);
    assert_eq!(ds1.samples, ds2.samples, "generator must be deterministic");
    assert_eq!(
        ds1.summary.round_trip_failures, 0,
        "every synthetic sample must round-trip cleanly via GECToR edit tags"
    );
    assert!(ds1.summary.edit_tag_vocab_size >= 15);
    assert!(!ds1.summary.counts_by_kind.is_empty());

    // Assert zero clean-sentence leakage across train/dev/frozen_test splits.
    let mut train_texts = BTreeSet::new();
    let mut dev_texts = BTreeSet::new();
    let mut frozen_texts = BTreeSet::new();
    for sample in &ds1.samples {
        match sample.split {
            DatasetSplit::Train => {
                train_texts.insert((&sample.lang, &sample.clean_text));
            }
            DatasetSplit::Dev => {
                dev_texts.insert((&sample.lang, &sample.clean_text));
            }
            DatasetSplit::FrozenTest => {
                frozen_texts.insert((&sample.lang, &sample.clean_text));
            }
        }
    }
    assert!(!train_texts.is_empty() && !dev_texts.is_empty() && !frozen_texts.is_empty());
    assert!(train_texts.is_disjoint(&frozen_texts));
    assert!(dev_texts.is_disjoint(&frozen_texts));
    assert!(train_texts.is_disjoint(&dev_texts));

    let mut engine = AnalysisEngine::new();
    let eval = evaluate_baseline_on_frozen(&mut engine, &ds1);
    assert!(eval.evaluated_samples > 0);
    assert_eq!(eval.frozen_manifest_digest, ds1.frozen_manifest_digest);
    let m = &eval.overall;
    for v in [m.precision, m.recall, m.f05] {
        assert!(
            v.is_finite() && (0.0..=1.0).contains(&v),
            "metric out of range: {m:?}"
        );
    }
    assert_eq!(
        *m,
        crate::edit_tags::EditF05Metrics::from_counts(m.tp, m.fp, m.fn_count),
        "reported metrics must be derived from the TP/FP/FN counts"
    );
}

#[test]
fn gector_two_head_decoder_calibration_and_hybrid_fusion_work_end_to_end() {
    use crate::edit_tags::GectorEditTag;
    use crate::gector_model::{
        CompactGectorTagger, GectorCalibrationConfig, StagedTrainConfig, decode_two_head_logits,
    };
    use crate::synthetic::{
        CorruptionConfig, builtin_seed_sentences, evaluate_baseline_on_frozen,
        generate_synthetic_dataset,
    };

    // 1. Two-head decoder enforces min_error_prob gate and keep_bias precision preference.
    let vocab = vec!["$KEEP".to_owned(), "$REPLACE_não".to_owned()];
    let edit_logits = vec![vec![2.0, -2.0], vec![0.1, 0.4]];
    let low_err = decode_two_head_logits(
        &vocab,
        0,
        &edit_logits,
        &[0.05, 0.20],
        GectorCalibrationConfig {
            keep_bias: 0.0,
            min_error_prob: 0.35,
            min_edit_confidence: 0.40,
            max_iterations: 3,
        },
    );
    assert!(low_err.gated_by_min_error_prob);
    assert!(low_err.tags.iter().all(GectorEditTag::is_keep));

    let biased = decode_two_head_logits(
        &vocab,
        0,
        &edit_logits,
        &[0.10, 0.90],
        GectorCalibrationConfig {
            keep_bias: 0.30,
            min_error_prob: 0.35,
            min_edit_confidence: 0.40,
            max_iterations: 3,
        },
    );
    assert!(!biased.gated_by_min_error_prob);
    assert_eq!(biased.tags[1], GectorEditTag::Keep);

    let active = decode_two_head_logits(
        &vocab,
        0,
        &edit_logits,
        &[0.10, 0.90],
        GectorCalibrationConfig {
            keep_bias: 0.0,
            min_error_prob: 0.35,
            min_edit_confidence: 0.40,
            max_iterations: 3,
        },
    );
    assert_eq!(active.tags[1], GectorEditTag::Replace("não".to_owned()));

    // 2. Staged 3-stage training + Dev-only calibration + hybrid frozen evaluation.
    let dataset =
        generate_synthetic_dataset(&builtin_seed_sentences(), &CorruptionConfig::default());
    let bundle = CompactGectorTagger::train_and_calibrate(&dataset, StagedTrainConfig::default());
    assert_eq!(bundle.stages.len(), 3);
    assert!(bundle.calibration_report.grid_candidates_evaluated >= 20);
    assert!(bundle.tagger.model_digest != 0);

    // Hybrid engine keeps Spelling/Rule precedence while allowing Model findings.
    let mut engine = AnalysisEngine::new();
    let baseline = evaluate_baseline_on_frozen(&mut engine, &dataset);
    engine.set_gector_tagger(Some(bundle.tagger.clone()));
    let hybrid = evaluate_baseline_on_frozen(&mut engine, &dataset);
    assert_eq!(hybrid.evaluated_samples, baseline.evaluated_samples);
    assert!(
        hybrid.overall.f05 >= baseline.overall.f05 - 0.05,
        "hybrid F0.5 ({:.4}) should stay competitive with baseline ({:.4})",
        hybrid.overall.f05,
        baseline.overall.f05
    );
}

#[test]
fn gector_distillation_int8_quantization_and_sentence_cache_work() {
    use crate::gector_model::{CompactGectorTagger, DistillationConfig, StagedTrainConfig};
    use crate::synthetic::{
        CorruptionConfig, DatasetSplit, builtin_seed_sentences, generate_synthetic_dataset,
    };

    let dataset =
        generate_synthetic_dataset(&builtin_seed_sentences(), &CorruptionConfig::default());
    let bundle = CompactGectorTagger::train_and_calibrate(&dataset, StagedTrainConfig::default());
    let fp32_mem = bundle.tagger.estimated_memory_bytes();

    // 1. Distill into a feature-pruned student and quantize to sparse symmetric INT8.
    let (student, distill_report) = bundle.tagger.distill_student(
        &dataset,
        DistillationConfig {
            max_features: 420,
            ..DistillationConfig::default()
        },
    );
    assert!(distill_report.student_features <= 420);
    assert!(distill_report.student_features < distill_report.teacher_features);

    let quantized = student.quantize_int8(0.01);
    let int8_mem = quantized.estimated_memory_bytes();
    assert!(
        int8_mem < fp32_mem,
        "quantized INT8 memory ({int8_mem} B) must be smaller than FP32 teacher ({fp32_mem} B)"
    );
    assert!(quantized.non_zero_edit_entries() > 0);

    let dev_samples: Vec<_> = dataset
        .samples
        .iter()
        .filter(|s| s.split == DatasetSplit::Dev)
        .collect();
    let q_dev = quantized.evaluate_samples(&dev_samples, quantized.calibration);
    for v in [q_dev.precision, q_dev.recall, q_dev.f05] {
        assert!(
            v.is_finite() && (0.0..=1.0).contains(&v),
            "metric out of range: {q_dev:?}"
        );
    }
    // Quantization must not wreck the float student on the same dev samples.
    let student_dev = student.evaluate_samples(&dev_samples, student.calibration);
    assert!(
        q_dev.f05 >= student_dev.f05 - 0.1,
        "INT8 F0.5 ({:.4}) regressed vs float student ({:.4})",
        q_dev.f05,
        student_dev.f05
    );

    // 2. Engine activates quantized tagger and hits dedicated GECToR sentence cache when goals change.
    let mut engine = AnalysisEngine::new();
    engine.set_quantized_gector_tagger(Some(quantized));
    assert!(engine.has_gector_tagger());
    assert!(engine.gector_is_quantized());

    let mut doc = Document::new();
    doc.set_text("Voce nao pode revisar o relatorio hoje.")
        .expect("valid text");
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();

    let _ = engine
        .analyze_fast(
            &doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &dict,
            &ignored,
            &guide,
        )
        .expect("cold run");
    assert_eq!(engine.gector_cache_misses(), 1);
    assert_eq!(engine.gector_cache_hits(), 0);

    // Changing WritingGoals misses sentence_cache, but MUST hit gector_sentence_cache.
    let formal = WritingGoals {
        formality: grammarcraft_core::Formality::Formal,
        ..WritingGoals::default()
    };
    let _ = engine
        .analyze_fast(&doc, Some("pt-BR"), formal, &dict, &ignored, &guide)
        .expect("goals-changed run");
    assert_eq!(engine.gector_cache_misses(), 1);
    assert_eq!(engine.gector_cache_hits(), 1);
    assert!(engine.estimated_memory_bytes() >= engine.gector_memory_bytes());
}

#[test]
fn phase5_clarity_tone_module_is_decoupled_and_off_realtime_hot_path() {
    use crate::clarity_tone::{ClarityToneAnalyzer, ClarityToneOptions};

    let mut doc = Document::new();
    doc.set_text(
        "Maybe the report was written by the team in order to make a decision. \
         Please note that we must ship immediately, thanks!",
    )
    .expect("valid text");
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();
    let goals = WritingGoals::default();

    // 1. Real-time hot path (`analyze_fast`) NEVER runs clarity/tone rules.
    let mut fast_engine = AnalysisEngine::new();
    let fast_rep = fast_engine
        .analyze_fast(&doc, Some("en-US"), goals, &dict, &ignored, &guide)
        .expect("fast analysis succeeds");
    assert!(fast_rep.tone.dominant.is_empty());
    assert!(
        !fast_rep
            .issues
            .iter()
            .any(|i| i.rule_id.starts_with("clarity.")
                || i.rule_id.starts_with("style.")
                || i.rule_id.starts_with("tone.")
                || i.rule_id.starts_with("inclusive.")
                || i.rule_id.starts_with("variant.")),
        "analyze_fast leaked clarity/tone findings onto critical path: {:?}",
        fast_rep.issues
    );

    // 2. Separate optional `ClarityToneAnalyzer` produces clarity issues + tone profile + independent cache.
    let mut ct = ClarityToneAnalyzer::new();
    let ct_rep = ct
        .analyze(
            &doc,
            Some("en-US"),
            goals,
            &dict,
            &ignored,
            ClarityToneOptions::default(),
        )
        .expect("clarity_tone succeeds");
    assert_eq!(ct.cache_misses(), 1);
    assert_eq!(ct.cache_hits(), 0);
    assert!(
        !ct_rep.issues.is_empty(),
        "expected clarity findings from decoupled analyzer"
    );
    assert!(
        !ct_rep.tone.dominant.is_empty(),
        "expected tone signals from decoupled analyzer"
    );
    assert!(
        !ct_rep
            .issues
            .iter()
            .any(|i| i.rule_id.starts_with("proof.") || i.rule_id.starts_with("model.")),
        "clarity_tone analyzer must not run hot-path spelling/model checks"
    );

    // Second call hits independent clarity_tone cache without touching AnalysisEngine.
    let ct_rep2 = ct
        .analyze(
            &doc,
            Some("en-US"),
            goals,
            &dict,
            &ignored,
            ClarityToneOptions::default(),
        )
        .expect("cached clarity_tone succeeds");
    assert_eq!(ct_rep2, ct_rep);
    assert_eq!(ct.cache_hits(), 1);

    // 3. Options can selectively disable clarity or tone (or both).
    let tone_only = ct
        .analyze(
            &doc,
            Some("en-US"),
            goals,
            &dict,
            &ignored,
            ClarityToneOptions {
                include_clarity: false,
                include_tone: true,
                include_inclusive_formality: false,
                include_regional_variants: false,
            },
        )
        .expect("tone-only succeeds");
    assert!(!tone_only.tone.dominant.is_empty());
    assert!(
        !tone_only
            .issues
            .iter()
            .any(|i| i.rule_id.starts_with("clarity."))
    );

    let off = ct
        .analyze(
            &doc,
            Some("en-US"),
            goals,
            &dict,
            &ignored,
            ClarityToneOptions::disabled(),
        )
        .expect("disabled clarity_tone succeeds");
    assert!(off.issues.is_empty());
    assert!(off.tone.dominant.is_empty());
}

#[test]
fn hostile_inputs_never_panic_across_all_languages() {
    use grammarcraft_core::CoreError;

    use crate::suggest_rewrites;

    let huge_ascii_token = "a".repeat(512);
    let huge_accented_token = "É".repeat(400);
    let unspaced_1000 = "palavralonga".repeat(84);
    let unspaced_casefold_1000 = "İẞKa".repeat(250);

    let hostile_inputs: Vec<&str> = vec![
        "",
        "   \t\n\r\n   ",
        "Hello\0world\0this\0is\0null.",
        "\u{202e}This is RTL override \u{202e}text in order to test.",
        "Cafe\u{0301} na\u{0308}o e\u{0301} combina\u{0327}o\u{0303}es com acento\u{0301}.",
        "İstanbul ẞtrasse Kelvin İNFO ẞ K in order to test com o intuito de.",
        "Ship 🚀🔥✨ tomorrow 👨‍👩‍👧‍👦🎉 with team 💻 in order to win!",
        "Check https://example.com/a/b?x=1&y=2#top and user+tag@sub.example.org today.",
        "Wait..........!!!!!!??????------;;;;;;::::::,,,,,,",
        huge_ascii_token.as_str(),
        huge_accented_token.as_str(),
        unspaced_1000.as_str(),
        unspaced_casefold_1000.as_str(),
        "\u{202e}İẞK\0Cafe\u{0301} 🚀 https://a.b/c ..... a gente vamos in order to!",
    ];

    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();
    let goals = WritingGoals::default();

    for lang in ["en-US", "pt-BR", "es-ES"] {
        let mut engine = AnalysisEngine::new();

        // Empty Document::new() must also analyze cleanly with zero issues.
        let empty_doc = Document::new();
        let empty_report = engine
            .analyze(&empty_doc, Some(lang), goals, &dict, &ignored, &guide)
            .expect("empty document analysis must succeed");
        assert!(empty_report.issues.is_empty());

        for input in &hostile_inputs {
            let rewrites = suggest_rewrites(input, lang);
            for proposal in &rewrites.proposals {
                assert!(
                    proposal.start <= proposal.end && proposal.end <= input.len(),
                    "invalid rewrite byte span {}..{} for len {} (lang={lang})",
                    proposal.start,
                    proposal.end,
                    input.len()
                );
                assert!(
                    input.is_char_boundary(proposal.start) && input.is_char_boundary(proposal.end),
                    "non-UTF8 rewrite boundary {}..{} (lang={lang})",
                    proposal.start,
                    proposal.end
                );
                assert!(proposal.char_start <= proposal.char_end);
            }

            let mut doc = Document::new();
            let set_res = doc.set_text(input);
            if input.trim().is_empty() {
                assert!(
                    matches!(set_res, Err(CoreError::EmptyText)),
                    "blank input must return EmptyText"
                );
                continue;
            }
            set_res.expect("non-blank hostile input should load into Document");

            let full_report = engine
                .analyze(&doc, Some(lang), goals, &dict, &ignored, &guide)
                .expect("analyze must not error on hostile input");
            let fast_report = engine
                .analyze_fast(&doc, Some(lang), goals, &dict, &ignored, &guide)
                .expect("analyze_fast must not error on hostile input");

            for report in [&full_report, &fast_report] {
                for issue in &report.issues {
                    let start = issue.span.start();
                    let end = issue.span.end();
                    assert!(
                        start <= end && end <= doc.text().len(),
                        "out-of-bounds TextSpan {start}..{end} for len {} (lang={lang}, rule={})",
                        doc.text().len(),
                        issue.rule_id
                    );
                    assert!(
                        doc.text().is_char_boundary(start) && doc.text().is_char_boundary(end),
                        "non-UTF8 TextSpan boundary {start}..{end} (lang={lang}, rule={})",
                        issue.rule_id
                    );
                    assert!(
                        issue.span.slice(doc.text()).is_ok(),
                        "TextSpan::slice failed for {start}..{end} (lang={lang}, rule={})",
                        issue.rule_id
                    );
                }
            }
        }
    }
}

#[test]
fn multi_paragraph_realistic_document_caches_per_sentence() {
    let document_text = [
        "Nos fomos a reuniao ontem com o intuito de revisar o relatorio final. \
         A gente vamos entregar tudo amanha sem atraso.",
        "A equipe de engenharia concluiu a migração dos bancos de dados sem interrupções para os clientes. \
         Todos os indicadores de desempenho permaneceram estáveis durante a janela de manutenção.",
        "Voce nao precisa enviar os documento antes da aprovacao. \
         Houveram muitos problemas sobre o novo cronograma do projeto.",
        "Teh quarterly report was reviewed in order to finalize the release notes. \
         Their going to deploy the update before noon.",
        "Our engineering team completed the migration smoothly and verified every automated check across all environments. \
         Telemetry shows steady latency and zero elevated error rates.",
        "Please review the the draft carefully before publishing it to customers. \
         The server was restarted by the operator to resolve the timeout.",
    ]
    .join("\n\n");

    assert_eq!(document_text.split("\n\n").count(), 6);

    let mut doc = Document::new();
    doc.set_text(&document_text)
        .expect("realistic 6-paragraph document is valid");
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();
    let goals = WritingGoals::default();

    let mut engine = AnalysisEngine::new();

    // 1. Cold PT-BR pass across all 6 paragraphs.
    let cold_pt = engine
        .analyze(&doc, Some("pt-BR"), goals, &dict, &ignored, &guide)
        .expect("cold PT-BR analysis succeeds");
    assert!(
        !cold_pt.issues.is_empty(),
        "expected issues in multi-paragraph document with deliberate errors"
    );
    for issue in &cold_pt.issues {
        assert!(issue.span.slice(doc.text()).is_ok());
    }
    let pt_cold_misses = engine.cache_misses();
    assert!(
        pt_cold_misses >= 6,
        "expected at least 6 sentence cache misses across 6 paragraphs, got {pt_cold_misses}"
    );
    assert_eq!(engine.cache_hits(), 0);

    // 2. Warm second pass must hit sentence cache cleanly and match exact output.
    let warm_pt = engine
        .analyze(&doc, Some("pt-BR"), goals, &dict, &ignored, &guide)
        .expect("warm PT-BR analysis succeeds");

    assert_eq!(warm_pt, cold_pt);
    assert!(engine.cache_hits() > 0);
    assert_eq!(engine.cache_hits(), pt_cold_misses);
    assert_eq!(engine.cache_misses(), pt_cold_misses);

    // 3. Cold + warm EN-US pass on the same 6-paragraph document.
    let cold_en = engine
        .analyze(&doc, Some("en-US"), goals, &dict, &ignored, &guide)
        .expect("cold EN-US analysis succeeds");
    assert!(!cold_en.issues.is_empty());
    let misses_after_en_cold = engine.cache_misses();
    assert!(misses_after_en_cold > pt_cold_misses);

    let hits_before_en_warm = engine.cache_hits();
    let warm_en = engine
        .analyze(&doc, Some("en-US"), goals, &dict, &ignored, &guide)
        .expect("warm EN-US analysis succeeds");
    assert_eq!(warm_en, cold_en);
    assert!(engine.cache_hits() > hits_before_en_warm);
    assert_eq!(engine.cache_misses(), misses_after_en_cold);
}
