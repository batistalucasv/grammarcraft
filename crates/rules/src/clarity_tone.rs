//! Optional Clarity & Tone analysis module.
//!
//! Architectural invariant:
//! - Clarity, readability, inclusive/formality, regional variant, and document tone checks are
//!   exposed through [`ClarityToneAnalyzer`], which keeps its own cache separate from the
//!   hot-path sentence/GECToR caches and is intended to run on demand.
//! - [`crate::AnalysisEngine::analyze_fast`] (the real-time keystroke path) defers these checks
//!   entirely. The full [`crate::AnalysisEngine::analyze`] still calls
//!   [`collect_paragraph_findings`] so that its results include clarity and tone findings.
//! - Callers invoke [`ClarityToneAnalyzer::analyze`] asynchronously / on-demand (e.g., via
//!   `POST /v1/clarity-tone`, `review.clarity_tone`, or an opt-in idle UI pass) without competing
//!   for or invalidating the hot-path caches.

use std::collections::HashMap;

use craft_proof::ProofLang;
use grammarcraft_core::{
    CoreResult, Document, IgnoredIssueSet, Issue, IssueList, PersonalDictionary,
    ReadabilityMetrics, ToneProfile, WritingGoals,
};

use crate::{
    RawFinding, clarity, fnv_mix, fusion, inclusive_formality, proof_adapter, push_raw_finding,
    scoring, segmentation, tone, variants,
};

/// Maximum cached clarity & tone reports held by [`ClarityToneAnalyzer`].
const MAX_CLARITY_TONE_CACHE: usize = 256;

/// Feature toggles for the optional, off-hot-path [`ClarityToneAnalyzer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClarityToneOptions {
    pub include_clarity: bool,
    pub include_tone: bool,
    pub include_inclusive_formality: bool,
    pub include_regional_variants: bool,
}

impl Default for ClarityToneOptions {
    fn default() -> Self {
        Self {
            include_clarity: true,
            include_tone: true,
            include_inclusive_formality: true,
            include_regional_variants: true,
        }
    }
}

impl ClarityToneOptions {
    pub const fn disabled() -> Self {
        Self {
            include_clarity: false,
            include_tone: false,
            include_inclusive_formality: false,
            include_regional_variants: false,
        }
    }

    pub const fn any_enabled(self) -> bool {
        self.include_clarity
            || self.include_tone
            || self.include_inclusive_formality
            || self.include_regional_variants
    }
}

/// Output of an optional off-hot-path clarity & tone pass.
#[derive(Debug, Clone, PartialEq)]
pub struct ClarityToneReport {
    pub language_tag: String,
    pub readability: ReadabilityMetrics,
    pub tone: ToneProfile,
    pub issues: Vec<Issue>,
}

/// Dedicated clarity & tone analyzer kept strictly off the real-time keystroke proofing path.
#[derive(Debug, Default)]
pub struct ClarityToneAnalyzer {
    cache: HashMap<u64, CachedClarityTone>,
    cache_hits: u64,
    cache_misses: u64,
}

#[derive(Debug, Clone)]
struct CachedClarityTone {
    language_tag: String,
    readability: ReadabilityMetrics,
    tone: ToneProfile,
    raw_findings: Vec<(usize, RawFinding)>,
}

impl ClarityToneAnalyzer {
    pub fn new() -> Self {
        Self::default()
    }

    pub const fn cache_hits(&self) -> u64 {
        self.cache_hits
    }

    pub const fn cache_misses(&self) -> u64 {
        self.cache_misses
    }

    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// Runs optional clarity, inclusive/formality, regional variant, readability, and tone
    /// analysis independently of [`crate::AnalysisEngine`]'s real-time proofing pipeline.
    pub fn analyze(
        &mut self,
        doc: &Document,
        language_tag: Option<&str>,
        goals: WritingGoals,
        personal_dict: &PersonalDictionary,
        ignored: &IgnoredIssueSet,
        options: ClarityToneOptions,
    ) -> CoreResult<ClarityToneReport> {
        let (proof_lang, canonical_tag) = proof_adapter::resolve_lang(language_tag);
        let text = doc.text();
        let stats = doc.stats();
        let readability = scoring::compute_readability(text, &stats, proof_lang);

        if text.is_empty() || !options.any_enabled() {
            return Ok(ClarityToneReport {
                language_tag: canonical_tag,
                readability,
                tone: ToneProfile::default(),
                issues: Vec::new(),
            });
        }

        let key = clarity_tone_cache_key(text, &canonical_tag, goals, options);
        let entry = if let Some(cached) = self.cache.get(&key) {
            self.cache_hits = self.cache_hits.saturating_add(1);
            cached.clone()
        } else {
            self.cache_misses = self.cache_misses.saturating_add(1);
            let computed =
                compute_clarity_tone(text, proof_lang, canonical_tag, readability, goals, options);
            if self.cache.len() >= MAX_CLARITY_TONE_CACHE {
                self.cache.clear();
            }
            self.cache.insert(key, computed.clone());
            computed
        };

        let mut issue_list = IssueList::new();
        for (base_offset, finding) in entry.raw_findings {
            push_raw_finding(
                &mut issue_list,
                text,
                base_offset,
                finding,
                personal_dict,
                ignored,
            )?;
        }

        Ok(ClarityToneReport {
            language_tag: entry.language_tag,
            readability: entry.readability,
            tone: entry.tone,
            issues: issue_list.into_vec(),
        })
    }
}

pub(crate) fn collect_paragraph_findings(
    para_text: &str,
    proof_lang: ProofLang,
    goals: WritingGoals,
    options: ClarityToneOptions,
) -> Vec<RawFinding> {
    let mut findings = Vec::new();
    if options.include_regional_variants {
        findings.extend(variants::check_paragraph(para_text, proof_lang, goals));
    }
    if options.include_clarity {
        findings.extend(clarity::check_paragraph(para_text, proof_lang, goals));
    }
    if options.include_inclusive_formality {
        findings.extend(inclusive_formality::check_paragraph(
            para_text, proof_lang, goals,
        ));
    }
    findings
}

fn compute_clarity_tone(
    text: &str,
    proof_lang: ProofLang,
    canonical_tag: String,
    readability: ReadabilityMetrics,
    goals: WritingGoals,
    options: ClarityToneOptions,
) -> CachedClarityTone {
    let tone_profile = if options.include_tone {
        tone::analyze_tone(text)
    } else {
        ToneProfile::default()
    };

    let mut raw_findings = Vec::new();
    for (para_start, para_text) in segmentation::paragraph_slices(text) {
        let para_raw = collect_paragraph_findings(para_text, proof_lang, goals, options);
        for finding in fusion::fuse_findings(para_raw) {
            raw_findings.push((para_start, finding));
        }
    }

    if options.include_tone {
        for finding in tone::check_document_tone_shifts(text, proof_lang, goals) {
            raw_findings.push((0, finding));
        }
    }

    CachedClarityTone {
        language_tag: canonical_tag,
        readability,
        tone: tone_profile,
        raw_findings,
    }
}

fn clarity_tone_cache_key(
    text: &str,
    lang_tag: &str,
    goals: WritingGoals,
    options: ClarityToneOptions,
) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    fnv_mix(&mut hash, text.as_bytes());
    fnv_mix(&mut hash, &[0xfd]);
    fnv_mix(&mut hash, lang_tag.as_bytes());
    fnv_mix(&mut hash, &[0xfd]);
    fnv_mix(&mut hash, goals.audience.as_str().as_bytes());
    fnv_mix(&mut hash, goals.formality.as_str().as_bytes());
    fnv_mix(&mut hash, goals.context.as_str().as_bytes());
    fnv_mix(&mut hash, goals.purpose.as_str().as_bytes());
    fnv_mix(
        &mut hash,
        &[
            u8::from(goals.inclusive_language),
            u8::from(options.include_clarity),
            u8::from(options.include_tone),
            u8::from(options.include_inclusive_formality),
            u8::from(options.include_regional_variants),
        ],
    );
    hash
}
