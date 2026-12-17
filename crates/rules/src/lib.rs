#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod case_fold;
mod clarity;
pub mod clarity_tone;
mod contextual;
mod data;
pub mod declarative_rules;
pub mod edit_tags;
mod fusion;
pub mod gector_model;
mod grammar_deep;
mod inclusive_formality;
pub mod lang_detect;
mod proof_adapter;
mod pt_br_everyday;
pub mod rewrite;
mod scoring;
pub mod segmentation;
pub mod similarity;
mod spellcheck;
mod style_guide_eval;
pub mod synthetic;
mod tone;
pub mod upstream_ready;
mod variants;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use craft_proof::ProofLang;
use grammarcraft_core::{
    Confidence, CoreResult, Document, IgnoredIssueKey, IgnoredIssueSet, Issue, IssueCategory,
    IssueList, PersonalDictionary, ReadabilityMetrics, Replacement, Severity, StyleGuide, TextSpan,
    TextStats, ToneProfile, WritingGoals, WritingScore,
};

pub use lang_detect::detect_language;
pub use rewrite::{RewriteProposal, RewriteReport, suggest_rewrites};
pub use similarity::{LocalCorpusDoc, check_local_similarity};
pub use style_guide_eval::validate_style_rule;

/// Maximum paragraph cache entries held in memory by [`AnalysisEngine`].
const MAX_CACHE_ENTRIES: usize = 4_096;

/// Complete deterministic analysis output for a document.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisReport {
    pub language_tag: String,
    pub stats: TextStats,
    pub issues: Vec<Issue>,
    pub readability: ReadabilityMetrics,
    pub score: WritingScore,
    pub tone: ToneProfile,
}

/// Paragraph-relative finding before document-level filtering and [`IssueId`] assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawFinding {
    pub rule_id: &'static str,
    pub category: IssueCategory,
    pub severity: Severity,
    pub confidence: Confidence,
    pub rel_start: usize,
    pub rel_end: usize,
    pub title: String,
    pub explanation: String,
    pub replacements: Vec<Replacement>,
}

/// Active local GECToR tagger attached to [`AnalysisEngine`] (FP32 or INT8 sparse quantized).
#[derive(Debug)]
enum ActiveGectorTagger {
    Fp32(gector_model::CompactGectorTagger),
    Int8(gector_model::QuantizedGectorTagger),
}

impl ActiveGectorTagger {
    const fn model_digest(&self) -> u64 {
        match self {
            Self::Fp32(t) => t.model_digest,
            Self::Int8(t) => t.model_digest,
        }
    }

    const fn is_quantized(&self) -> bool {
        matches!(self, Self::Int8(_))
    }

    fn estimated_memory_bytes(&self) -> usize {
        match self {
            Self::Fp32(t) => t.estimated_memory_bytes(),
            Self::Int8(t) => t.estimated_memory_bytes(),
        }
    }

    fn findings_for_sentence(&self, sent_text: &str, lang: &str) -> Vec<RawFinding> {
        match self {
            Self::Fp32(t) => t.findings_for_sentence(sent_text, lang),
            Self::Int8(t) => t.findings_for_sentence(sent_text, lang),
        }
    }
}

/// Incremental deterministic rule engine with per-sentence caching, dedicated GECToR
/// sentence cache, and optional local GECToR tagger (FP32 or INT8 quantized).
#[derive(Debug, Default)]
pub struct AnalysisEngine {
    sentence_cache: HashMap<u64, Vec<RawFinding>>,
    gector_sentence_cache: HashMap<u64, Vec<RawFinding>>,
    cache_hits: u64,
    cache_misses: u64,
    gector_cache_hits: u64,
    gector_cache_misses: u64,
    gector_tagger: Option<ActiveGectorTagger>,
}

impl AnalysisEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_gector_tagger(&mut self, tagger: Option<gector_model::CompactGectorTagger>) {
        self.gector_tagger = tagger.map(ActiveGectorTagger::Fp32);
        self.clear_cache();
    }

    pub fn set_quantized_gector_tagger(
        &mut self,
        tagger: Option<gector_model::QuantizedGectorTagger>,
    ) {
        self.gector_tagger = tagger.map(ActiveGectorTagger::Int8);
        self.clear_cache();
    }

    pub fn gector_tagger(&self) -> Option<&gector_model::CompactGectorTagger> {
        match self.gector_tagger.as_ref() {
            Some(ActiveGectorTagger::Fp32(t)) => Some(t),
            _ => None,
        }
    }

    pub fn quantized_gector_tagger(&self) -> Option<&gector_model::QuantizedGectorTagger> {
        match self.gector_tagger.as_ref() {
            Some(ActiveGectorTagger::Int8(t)) => Some(t),
            _ => None,
        }
    }

    pub const fn has_gector_tagger(&self) -> bool {
        self.gector_tagger.is_some()
    }

    pub const fn gector_is_quantized(&self) -> bool {
        match self.gector_tagger.as_ref() {
            Some(t) => t.is_quantized(),
            None => false,
        }
    }

    pub const fn cache_hits(&self) -> u64 {
        self.cache_hits
    }

    pub const fn cache_misses(&self) -> u64 {
        self.cache_misses
    }

    pub const fn gector_cache_hits(&self) -> u64 {
        self.gector_cache_hits
    }

    pub const fn gector_cache_misses(&self) -> u64 {
        self.gector_cache_misses
    }

    pub fn sentence_cache_len(&self) -> usize {
        self.sentence_cache.len()
    }

    pub fn gector_cache_len(&self) -> usize {
        self.gector_sentence_cache.len()
    }

    pub fn gector_memory_bytes(&self) -> usize {
        self.gector_tagger
            .as_ref()
            .map_or(0, ActiveGectorTagger::estimated_memory_bytes)
    }

    /// Estimates resident heap footprint of the active tagger plus sentence/GECToR caches.
    pub fn estimated_memory_bytes(&self) -> usize {
        let sent_cache_bytes = estimate_cache_bytes(&self.sentence_cache);
        let gector_cache_bytes = estimate_cache_bytes(&self.gector_sentence_cache);
        std::mem::size_of::<Self>()
            + self.gector_memory_bytes()
            + sent_cache_bytes
            + gector_cache_bytes
    }

    pub fn clear_cache(&mut self) {
        self.sentence_cache.clear();
        self.gector_sentence_cache.clear();
    }

    /// Runs the full deterministic pipeline (critical proofing + clarity + tone).
    pub fn analyze(
        &mut self,
        doc: &Document,
        language_tag: Option<&str>,
        goals: WritingGoals,
        personal_dict: &PersonalDictionary,
        ignored: &IgnoredIssueSet,
        style_guide: &StyleGuide,
    ) -> CoreResult<AnalysisReport> {
        self.run_pipeline(
            doc,
            language_tag,
            goals,
            personal_dict,
            ignored,
            style_guide,
            false,
        )
    }

    /// Runs only the low-latency critical proofing pipeline (`spelling` + `grammar` + `style_guide`),
    /// deferring clarity and tone analysis off the real-time keystroke path.
    pub fn analyze_fast(
        &mut self,
        doc: &Document,
        language_tag: Option<&str>,
        goals: WritingGoals,
        personal_dict: &PersonalDictionary,
        ignored: &IgnoredIssueSet,
        style_guide: &StyleGuide,
    ) -> CoreResult<AnalysisReport> {
        self.run_pipeline(
            doc,
            language_tag,
            goals,
            personal_dict,
            ignored,
            style_guide,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn run_pipeline(
        &mut self,
        doc: &Document,
        language_tag: Option<&str>,
        goals: WritingGoals,
        personal_dict: &PersonalDictionary,
        ignored: &IgnoredIssueSet,
        style_guide: &StyleGuide,
        fast_only: bool,
    ) -> CoreResult<AnalysisReport> {
        let (proof_lang, canonical_tag) = proof_adapter::resolve_lang(language_tag);
        let text = doc.text();
        let stats = doc.stats();
        let readability = scoring::compute_readability(text, &stats, proof_lang);
        let tone = if fast_only {
            ToneProfile::default()
        } else {
            tone::analyze_tone(text)
        };

        if text.is_empty() {
            return Ok(AnalysisReport {
                language_tag: canonical_tag,
                stats,
                issues: Vec::new(),
                readability,
                score: WritingScore::default(),
                tone,
            });
        }

        let dict_gen = craft_proof::dictionary_generation();
        let guide_hash = hash_style_guide(style_guide);
        let model_digest = self
            .gector_tagger
            .as_ref()
            .map_or(0, ActiveGectorTagger::model_digest);
        let mut issue_list = IssueList::new();

        for (para_start, para_text) in segmentation::paragraph_slices(text) {
            let mut para_findings = Vec::new();
            for (sent_rel, sent_text) in sentence_slices(para_text) {
                let key = sentence_cache_key(
                    sent_text,
                    &canonical_tag,
                    goals,
                    dict_gen,
                    guide_hash,
                    fast_only,
                    model_digest,
                );
                let mut sent_findings = self.cached_or_compute(
                    key,
                    sent_text,
                    proof_lang,
                    &canonical_tag,
                    goals,
                    style_guide,
                );
                for finding in &mut sent_findings {
                    finding.rel_start = finding.rel_start.saturating_add(sent_rel);
                    finding.rel_end = finding.rel_end.saturating_add(sent_rel);
                }
                para_findings.extend(sent_findings);
            }
            if !fast_only {
                para_findings.extend(clarity_tone::collect_paragraph_findings(
                    para_text,
                    proof_lang,
                    goals,
                    clarity_tone::ClarityToneOptions::default(),
                ));
            }
            for finding in fusion::fuse_findings(para_findings) {
                push_raw_finding(
                    &mut issue_list,
                    text,
                    para_start,
                    finding,
                    personal_dict,
                    ignored,
                )?;
            }
        }

        if !fast_only {
            for finding in tone::check_document_tone_shifts(text, proof_lang, goals) {
                push_raw_finding(&mut issue_list, text, 0, finding, personal_dict, ignored)?;
            }
        }

        let issues = issue_list.into_vec();
        let score = WritingScore::compute(&issues, stats.words);

        Ok(AnalysisReport {
            language_tag: canonical_tag,
            stats,
            issues,
            readability,
            score,
            tone,
        })
    }

    fn cached_or_compute(
        &mut self,
        key: u64,
        sent_text: &str,
        proof_lang: ProofLang,
        canonical_tag: &str,
        goals: WritingGoals,
        style_guide: &StyleGuide,
    ) -> Vec<RawFinding> {
        if let Some(cached) = self.sentence_cache.get(&key) {
            self.cache_hits = self.cache_hits.saturating_add(1);
            return cached.clone();
        }
        self.cache_misses = self.cache_misses.saturating_add(1);
        let mut findings = compute_deterministic_findings(
            sent_text,
            proof_lang,
            canonical_tag,
            goals,
            style_guide,
        );
        if self.gector_tagger.is_some() {
            findings.extend(self.cached_gector_findings(sent_text, canonical_tag));
        }
        let computed = fusion::fuse_findings(findings);
        if self.sentence_cache.len() >= MAX_CACHE_ENTRIES {
            self.sentence_cache.clear();
        }
        self.sentence_cache.insert(key, computed.clone());
        computed
    }

    fn cached_gector_findings(&mut self, sent_text: &str, canonical_tag: &str) -> Vec<RawFinding> {
        let Some(tagger) = self.gector_tagger.as_ref() else {
            return Vec::new();
        };
        let gector_key = gector_cache_key(sent_text, canonical_tag, tagger.model_digest());
        if let Some(cached) = self.gector_sentence_cache.get(&gector_key) {
            self.gector_cache_hits = self.gector_cache_hits.saturating_add(1);
            return cached.clone();
        }
        self.gector_cache_misses = self.gector_cache_misses.saturating_add(1);
        let computed = tagger.findings_for_sentence(sent_text, canonical_tag);
        if self.gector_sentence_cache.len() >= MAX_CACHE_ENTRIES {
            self.gector_sentence_cache.clear();
        }
        self.gector_sentence_cache
            .insert(gector_key, computed.clone());
        computed
    }
}

fn sentence_slices(para_text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let bytes = para_text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if matches!(b, b'.' | b'!' | b'?') {
            let next_i = i + 1;
            if let Some(&after) = bytes.get(next_i)
                && after.is_ascii_whitespace()
            {
                if let Some(slice) = para_text.get(start..next_i) {
                    out.push((start, slice));
                }
                let mut ws_end = next_i;
                while bytes.get(ws_end).is_some_and(u8::is_ascii_whitespace) {
                    ws_end += 1;
                }
                start = ws_end;
                i = ws_end;
                continue;
            }
        }
        i += 1;
    }
    if start < para_text.len()
        && let Some(tail) = para_text.get(start..)
    {
        out.push((start, tail));
    }
    out
}

fn compute_deterministic_findings(
    sent_text: &str,
    proof_lang: ProofLang,
    canonical_tag: &str,
    goals: WritingGoals,
    style_guide: &StyleGuide,
) -> Vec<RawFinding> {
    // High-precision curated spelling (`PT_TYPOS` + `PT_SYMSPELL`) runs before the generic
    // system dictionary (`proof_adapter`) so curated fixes like `obrigdo -> obrigado`,
    // `trablho -> trabalho`, `analizar -> analisar`, and `apartir -> a partir` are never
    // shadowed by weaker Hunspell guesses (`obrigo`, `tralho`, `abalizar`, `partir`).
    let mut findings = spellcheck::check_paragraph(sent_text, proof_lang);
    for f in proof_adapter::check_paragraph(sent_text, proof_lang) {
        if !findings
            .iter()
            .any(|existing| existing.rel_start == f.rel_start && existing.rel_end == f.rel_end)
        {
            findings.push(f);
        }
    }
    findings.extend(upstream_ready::check_paragraph(sent_text, proof_lang));
    findings.extend(contextual::check_paragraph(sent_text, proof_lang));
    findings.extend(grammar_deep::check_paragraph(sent_text, proof_lang, goals));
    findings.extend(declarative_rules::check_paragraph(sent_text, proof_lang));
    findings.extend(style_guide_eval::check_paragraph(sent_text, style_guide));
    for f in pt_br_everyday::check_sentence(sent_text, canonical_tag) {
        if !findings
            .iter()
            .any(|existing| existing.rel_start < f.rel_end && f.rel_start < existing.rel_end)
        {
            findings.push(f);
        }
    }
    findings
}

fn gector_cache_key(sent_text: &str, lang_tag: &str, model_digest: u64) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    fnv_mix(&mut hash, sent_text.as_bytes());
    fnv_mix(&mut hash, &[0xfe]);
    fnv_mix(&mut hash, lang_tag.as_bytes());
    fnv_mix(&mut hash, &model_digest.to_le_bytes());
    hash
}

fn estimate_cache_bytes(cache: &HashMap<u64, Vec<RawFinding>>) -> usize {
    let entries: usize = cache
        .values()
        .map(|list| {
            let inner: usize = list
                .iter()
                .map(|f| {
                    std::mem::size_of::<RawFinding>()
                        + f.title.capacity()
                        + f.explanation.capacity()
                        + f.replacements
                            .iter()
                            .map(|r| {
                                std::mem::size_of::<Replacement>()
                                    + r.text.capacity()
                                    + r.label.as_ref().map_or(0, String::capacity)
                            })
                            .sum::<usize>()
                })
                .sum();
            std::mem::size_of::<u64>() + std::mem::size_of::<Vec<RawFinding>>() + inner
        })
        .sum();
    cache.capacity() * std::mem::size_of::<(u64, Vec<RawFinding>)>() + entries
}

pub(crate) fn push_raw_finding(
    issue_list: &mut IssueList,
    text: &str,
    base_offset: usize,
    finding: RawFinding,
    personal_dict: &PersonalDictionary,
    ignored: &IgnoredIssueSet,
) -> CoreResult<()> {
    let abs_start = base_offset.saturating_add(finding.rel_start);
    let abs_end = base_offset.saturating_add(finding.rel_end);
    let Ok(span) = TextSpan::new(text, abs_start, abs_end) else {
        return Ok(());
    };
    let snippet = span.slice(text).unwrap_or("");
    if is_suppressed(&finding, snippet, abs_start, personal_dict, ignored)? {
        return Ok(());
    }
    issue_list.push(
        finding.rule_id,
        finding.category,
        finding.severity,
        finding.confidence,
        span,
        finding.title,
        finding.explanation,
        finding.replacements,
    )?;
    Ok(())
}

fn is_suppressed(
    finding: &RawFinding,
    snippet: &str,
    abs_start: usize,
    personal_dict: &PersonalDictionary,
    ignored: &IgnoredIssueSet,
) -> CoreResult<bool> {
    if (finding.rule_id.starts_with("proof.spelling") || finding.rule_id == "model.gector")
        && personal_dict.contains(snippet)
    {
        return Ok(true);
    }
    let key = IgnoredIssueKey::new(finding.rule_id, abs_start, snippet)?;
    Ok(ignored.is_ignored(&key))
}

fn hash_style_guide(style_guide: &StyleGuide) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    style_guide.hash(&mut hasher);
    hasher.finish()
}

fn sentence_cache_key(
    sent_text: &str,
    lang_tag: &str,
    goals: WritingGoals,
    dict_gen: u64,
    guide_hash: u64,
    fast_only: bool,
    model_digest: u64,
) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    fnv_mix(&mut hash, sent_text.as_bytes());
    fnv_mix(&mut hash, &[0xff]);
    fnv_mix(&mut hash, lang_tag.as_bytes());
    fnv_mix(&mut hash, &[0xff]);
    fnv_mix(&mut hash, goals.audience.as_str().as_bytes());
    fnv_mix(&mut hash, goals.formality.as_str().as_bytes());
    fnv_mix(&mut hash, goals.context.as_str().as_bytes());
    fnv_mix(&mut hash, goals.purpose.as_str().as_bytes());
    fnv_mix(
        &mut hash,
        &[u8::from(goals.inclusive_language), u8::from(fast_only)],
    );
    fnv_mix(&mut hash, &dict_gen.to_le_bytes());
    fnv_mix(&mut hash, &guide_hash.to_le_bytes());
    fnv_mix(&mut hash, &model_digest.to_le_bytes());
    hash
}

pub(crate) fn fnv_mix(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
}

#[cfg(test)]
mod benchmark;
#[cfg(test)]
mod tests;
