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
