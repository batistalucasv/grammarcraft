//! UTF-8-safe case-folding mapper from lowercased byte offsets back to original text spans.
//!
//! Unicode `.to_lowercase()` can change UTF-8 byte lengths (for example, `'İ'` U+0130 expands from
//! 2 bytes to 3 bytes `"i\u{0307}"`, `'ẞ'` U+1E9E shrinks from 3 bytes to 2 bytes `"ß"`, and `'K'`
//! U+212A shrinks from 3 bytes to 1 byte `"k"`). [`CaseFolded`] records per-byte source bounds so
//! rule scanners can match in the lowercased text and map every span back to exact,
//! char-boundary-safe byte offsets in the original string without panicking.

/// Lowercased view of a string together with a reverse byte-offset map into the original string.
#[derive(Debug, Clone)]
pub(crate) struct CaseFolded {
    lower: String,
    /// For each byte index `i` in `lower`, `(orig_start, orig_end)` is the UTF-8 byte span of the
    /// original character that produced `lower.as_bytes()[i]`.
    /// `None` on the ASCII fast path where `lower` and `orig` share identical byte offsets.
    byte_spans: Option<Vec<(usize, usize)>>,
}

impl CaseFolded {
    /// Builds a lowercased copy of `orig` and its reverse byte-offset map.
    pub(crate) fn new(orig: &str) -> Self {
        if orig.is_ascii() {
            return Self {
                lower: orig.to_ascii_lowercase(),
                byte_spans: None,
            };
        }

        let lower = orig.to_lowercase();
        let mut byte_spans = Vec::with_capacity(lower.len());
        for (orig_start, ch) in orig.char_indices() {
            let orig_end = orig_start + ch.len_utf8();
            let folded_len: usize = ch.to_lowercase().map(char::len_utf8).sum();
            byte_spans.resize(byte_spans.len() + folded_len, (orig_start, orig_end));
        }

        // Guard against any future contextual casing rule whose byte length diverges from
        // `char::to_lowercase` by rebuilding `lower` directly from per-char lowercasing.
        if byte_spans.len() != lower.len() {
            return Self::from_char_lowercase(orig);
        }

        Self {
            lower,
            byte_spans: Some(byte_spans),
        }
    }

    fn from_char_lowercase(orig: &str) -> Self {
        let mut lower = String::with_capacity(orig.len());
        let mut byte_spans = Vec::with_capacity(orig.len());
        for (orig_start, ch) in orig.char_indices() {
            let orig_end = orig_start + ch.len_utf8();
            let before = lower.len();
            for folded_ch in ch.to_lowercase() {
                lower.push(folded_ch);
            }
            let folded_len = lower.len() - before;
            byte_spans.resize(byte_spans.len() + folded_len, (orig_start, orig_end));
        }
        Self {
            lower,
            byte_spans: Some(byte_spans),
        }
    }

    /// Returns the lowercased text.
    pub(crate) fn as_str(&self) -> &str {
        &self.lower
    }

    /// Maps a byte offset in `self.as_str()` back to a valid UTF-8 char boundary in `orig`.
    pub(crate) fn map_offset(&self, orig: &str, lower_offset: usize) -> Option<usize> {
        if lower_offset > self.lower.len() {
            return None;
        }
        if lower_offset == self.lower.len() {
            return Some(orig.len());
        }
        let orig_offset = match &self.byte_spans {
            None => lower_offset,
            Some(spans) => spans.get(lower_offset)?.0,
        };
        orig.is_char_boundary(orig_offset).then_some(orig_offset)
    }

    /// Maps a half-open byte range `[lower_start, lower_end)` in `self.as_str()` back to a valid
    /// half-open UTF-8 char-boundary range `(orig_start, orig_end)` in `orig`.
    ///
    /// If either endpoint falls inside a multi-byte expansion (such as `'İ'` -> `"i\u{0307}"`),
    /// `orig_start` snaps to the start and `orig_end` snaps to the end of the enclosing original
    /// character so both returned indices are guaranteed char boundaries in `orig`.
    pub(crate) fn map_range(
        &self,
        orig: &str,
        lower_start: usize,
        lower_end: usize,
    ) -> Option<(usize, usize)> {
        if lower_start > lower_end || lower_end > self.lower.len() {
            return None;
        }
        if lower_start == lower_end {
            let offset = self.map_offset(orig, lower_start)?;
            return Some((offset, offset));
        }
        let (orig_start, orig_end) = match &self.byte_spans {
            None => (lower_start, lower_end),
            Some(spans) => {
                let orig_start = spans.get(lower_start)?.0;
                let orig_end = spans.get(lower_end.checked_sub(1)?)?.1;
                (orig_start, orig_end)
            }
        };
        (orig_start <= orig_end
            && orig.is_char_boundary(orig_start)
            && orig.is_char_boundary(orig_end))
        .then_some((orig_start, orig_end))
    }

    /// Maps `[lower_start, lower_end)` back to `(orig_start, orig_end, &orig[orig_start..orig_end])`.
    pub(crate) fn map_slice<'a>(
        &self,
        orig: &'a str,
        lower_start: usize,
        lower_end: usize,
    ) -> Option<(usize, usize, &'a str)> {
        let (orig_start, orig_end) = self.map_range(orig, lower_start, lower_end)?;
        let slice = orig.get(orig_start..orig_end)?;
        Some((orig_start, orig_end, slice))
    }
}

#[cfg(test)]
mod tests {
    use grammarcraft_core::{
        CoreResult, Document, Formality, IgnoredIssueSet, PersonalDictionary, StyleGuide,
        StyleRule, StyleRuleKind, WritingGoals,
    };

    use super::CaseFolded;
    use crate::AnalysisEngine;

    #[test]
    fn maps_ascii_and_pt_br_accents_accurately() {
        let ascii = "Hello World";
        let folded = CaseFolded::new(ascii);
        assert_eq!(folded.as_str(), "hello world");
        assert_eq!(folded.map_range(ascii, 0, 5), Some((0, 5)));
        assert_eq!(folded.map_slice(ascii, 6, 11), Some((6, 11, "World")));
        assert_eq!(folded.map_offset(ascii, ascii.len()), Some(ascii.len()));
        assert_eq!(folded.map_offset(ascii, ascii.len() + 1), None);

        let pt = "Ação, coração e café";
        let folded_pt = CaseFolded::new(pt);
        let cafe_lower = folded_pt.as_str().find("café");
        assert!(cafe_lower.is_some());
        if let Some(start) = cafe_lower {
            let end = start + "café".len();
            assert_eq!(
                folded_pt.map_slice(pt, start, end),
                Some((pt.len() - "café".len(), pt.len(), "café"))
            );
        }
    }

    #[test]
    fn maps_length_changing_unicode_without_panicking() {
        // 'İ' (2 -> 3 bytes), 'ẞ' (3 -> 2 bytes), 'K' (3 -> 1 byte)
        let orig = "İstanbul ẞ 10K in order to";
        let folded = CaseFolded::new(orig);
        assert_ne!(folded.as_str().len(), orig.len());

        let phrase = "in order to";
        let lower_start = folded.as_str().find(phrase);
        assert!(lower_start.is_some());
        if let Some(ls) = lower_start {
            let le = ls + phrase.len();
            let mapped = folded.map_slice(orig, ls, le);
            let expected_start = orig.find(phrase);
            assert!(expected_start.is_some());
            if let Some(es) = expected_start {
                assert_eq!(mapped, Some((es, es + phrase.len(), phrase)));
            }
        }

        // 'ẞ' shrinks from 3 bytes to 2 bytes ("ß")
        let sharp_s = folded.as_str().find('ß');
        assert!(sharp_s.is_some());
        if let Some(ls) = sharp_s {
            assert_eq!(
                folded.map_slice(orig, ls, ls + 'ß'.len_utf8()),
                Some((10, 13, "ẞ"))
            );
        }

        // 'K' shrinks from 3 bytes to 1 byte ("k")
        let kelvin = folded.as_str().find("10k");
        assert!(kelvin.is_some());
        if let Some(ls) = kelvin {
            assert_eq!(
                folded.map_slice(orig, ls, ls + "10k".len()),
                Some((14, 19, "10K"))
            );
        }

        // Mid-expansion range inside 'İ' ("i\u{0307}") snaps cleanly to full 'İ' (0..2).
        assert_eq!(folded.map_slice(orig, 0, 1), Some((0, 2, "İ")));
        assert_eq!(folded.map_slice(orig, 1, 3), Some((0, 2, "İ")));
        assert_eq!(folded.map_slice(orig, 0, 4), Some((0, 3, "İs")));
        assert_eq!(
            folded.map_offset(orig, folded.as_str().len()),
            Some(orig.len())
        );
    }

    #[test]
    fn maps_balanced_expansion_and_shrinkage_accurately() {
        // 'İ' (+1 byte) and 'ẞ' (-1 byte) cancel out in total length, yet intermediate offsets shift!
        let orig = "İ target ẞ";
        let folded = CaseFolded::new(orig);
        assert_eq!(folded.as_str().len(), orig.len());

        let ls = folded.as_str().find("target");
        let es = orig.find("target");
        assert!(ls.is_some() && es.is_some());
        if let (Some(ls), Some(es)) = (ls, es) {
            assert_ne!(ls, es);
            assert_eq!(
                folded.map_slice(orig, ls, ls + "target".len()),
                Some((es, es + "target".len(), "target"))
            );
        }
    }

    fn assert_all_spans_valid(text: &str, issues: &[grammarcraft_core::Issue]) {
        for issue in issues {
            let start = issue.span.start();
            let end = issue.span.end();
            assert!(
                text.is_char_boundary(start)
                    && text.is_char_boundary(end)
                    && start <= end
                    && text.get(start..end).is_some(),
                "invalid UTF-8 span {:?} for rule {} in {:?}",
                issue.span,
                issue.rule_id,
                text
            );
        }
    }

    #[test]
    fn end_to_end_en_rules_fire_with_istanbul_prefix() -> CoreResult<()> {
        let text = "İstanbul: in order to make a decision, we should utilize this very unique grammarcraft tool. \
            Their is a bug, however, the note was write by the chairman and we don't know why.";
        let mut doc = Document::new();
        doc.set_text(text)?;

        let mut guide = StyleGuide::new();
        guide.add_rule(StyleRule::new(
            "prefer-use",
            StyleRuleKind::PreferredTerm {
                discouraged: "utilize".to_owned(),
                preferred: "use".to_owned(),
                rationale: "Prefer plain English.".to_owned(),
            },
        )?)?;
        guide.add_rule(StyleRule::new(
            "brand-grammarcraft",
            StyleRuleKind::BrandCasing {
                exact: "GrammarCraft".to_owned(),
                rationale: "Preserve official product casing.".to_owned(),
            },
        )?)?;

        let goals = WritingGoals {
            formality: Formality::Formal,
            inclusive_language: true,
            ..WritingGoals::default()
        };

        let mut engine = AnalysisEngine::new();
        let report = engine.analyze(
            &doc,
            Some("en-US"),
            goals,
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &guide,
        )?;

        assert_all_spans_valid(text, &report.issues);

        let has = |rule_id: &str, expected_slice: &str| {
            report
                .issues
                .iter()
                .any(|i| i.rule_id == rule_id && i.span.slice(text).ok() == Some(expected_slice))
        };

        assert!(
            has("clarity.redundancy", "in order to"),
            "clarity redundancy missed"
        );
        assert!(
            has("clarity.redundancy", "very unique"),
            "clarity very unique missed"
        );
        assert!(
            has("clarity.nominalization", "make a decision"),
            "clarity nominalization missed"
        );
        assert!(
            has("style_guide.preferred_term", "utilize"),
            "style_guide preferred_term missed"
        );
        assert!(
            has("style_guide.brand_casing", "grammarcraft"),
            "style_guide brand_casing missed"
        );
        assert!(
            has("contextual.confusable", "Their"),
            "contextual confusable missed"
        );
        assert!(
            has("grammar.comma_splice", ", however, "),
            "grammar_deep comma splice missed"
        );
        assert!(
            has("grammar.en_participle", "was write"),
            "spellcheck en_participle missed"
        );
        assert!(
            has("clarity.formality", "don't"),
            "inclusive_formality formality missed"
        );
        assert!(
            has("style.inclusive", "chairman"),
            "inclusive_formality inclusive missed"
        );

        // Tone formality shift across paragraphs with 'İ' in both paragraphs,
        // relying on `score_phrase_cues` ("in accordance with") in paragraph 1.
        let tone_text = "İstanbul: In accordance with the specification, the schedule stands.\n\n\
            İstanbul: Hey folks, gonna ship this awesome update!!";
        let mut tone_doc = Document::new();
        tone_doc.set_text(tone_text)?;
        let tone_report = engine.analyze(
            &tone_doc,
            Some("en-US"),
            goals,
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )?;
        assert_all_spans_valid(tone_text, &tone_report.issues);
        assert!(
            tone_report
                .issues
                .iter()
                .any(|i| i.rule_id == "tone.formality_shift"
                    && i.span.slice(tone_text).ok() == Some("Hey")),
            "tone formality_shift missed with İstanbul prefix"
        );
        Ok(())
    }

    #[test]
    fn end_to_end_pt_br_rules_fire_with_istanbul_prefix() -> CoreResult<()> {
        let text = "İstanbul: Ficou cada vez mas claro a anos. Fazem muitos anos que houveram problemas a nível de projeto.";
        let mut doc = Document::new();
        doc.set_text(text)?;

        let mut engine = AnalysisEngine::new();
        let report = engine.analyze(
            &doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )?;

        assert_all_spans_valid(text, &report.issues);

        let has = |rule_id: &str, expected_slice: &str| {
            report
                .issues
                .iter()
                .any(|i| i.rule_id == rule_id && i.span.slice(text).ok() == Some(expected_slice))
        };

        assert!(
            has("contextual.confusable", "mas"),
            "PT-BR contextual mas/mais missed"
        );
        assert!(
            has("contextual.confusable", "a"),
            "PT-BR contextual a/há missed"
        );
        assert!(
            has("grammar.pt_existential", "houveram"),
            "PT-BR grammar_deep houveram missed"
        );
        assert!(
            has("grammar.pt_crase", "a nível de"),
            "PT-BR grammar_deep a nível de missed"
        );
        assert!(
            has("rule.pt.faz_tempo_haver", "Fazem muitos anos")
                || has("grammar.pt_existential", "Fazem"),
            "PT-BR declarative/existential Fazem missed"
        );

        // PT-BR tone phrase cues in both paragraphs ("diante do exposto" + "e aí") with 'İ' prefix.
        let pt_tone_text =
            "İstanbul: Diante do exposto, encaminhamos o parecer.\n\nİstanbul: E aí, tudo certo?";
        let mut pt_tone_doc = Document::new();
        pt_tone_doc.set_text(pt_tone_text)?;
        let pt_tone_report = engine.analyze(
            &pt_tone_doc,
            Some("pt-BR"),
            WritingGoals {
                formality: Formality::Formal,
                ..WritingGoals::default()
            },
            &PersonalDictionary::new(),
            &IgnoredIssueSet::new(),
            &StyleGuide::new(),
        )?;
        assert_all_spans_valid(pt_tone_text, &pt_tone_report.issues);
        assert!(
            pt_tone_report
                .issues
                .iter()
                .any(|i| i.rule_id == "tone.formality_shift"
                    && i.span.slice(pt_tone_text).ok() == Some("E aí")),
            "PT-BR tone formality_shift phrase cue span missed"
        );
        Ok(())
    }
}
