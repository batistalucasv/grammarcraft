//! Clean-room synthetic error generation, frozen split management, and baseline F0.5 evaluation.
//!
//! References (open scientific literature, clean-room implementation):
//! - Grundkiewicz et al. (2019), *Neural Grammatical Error Correction Systems with
//!   Unsupervised Pre-training on Synthetic Data* (NAACL 2019).
//! - Omelianchuk et al. (2020), *GECToR – Grammatical Error Correction: Tag, Not Rewrite*
//!   (ACL BEA Workshop 2020): iterative edit-tag sequence generation & inference.
//! - Bryant et al. (2017), *Automatic Annotation and Evaluation of Error Types for
//!   Grammatical Error Correction* (ERRANT, ACL 2017): edit-span F0.5 metric.

use std::collections::{BTreeMap, BTreeSet};

use grammarcraft_core::{Document, IgnoredIssueSet, PersonalDictionary, StyleGuide, WritingGoals};

use crate::AnalysisEngine;
use crate::edit_tags::{
    AlignmentPass, EditF05Metrics, extract_edit_tags, score_edit_pair, tokenize_gector,
};

pub const CLEAN_SEED_LICENSE: &str = "MIT OR Apache-2.0 (GrammarCraft clean-room original)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DatasetSplit {
    Train,
    Dev,
    FrozenTest,
}

impl DatasetSplit {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Train => "train",
            Self::Dev => "dev",
            Self::FrozenTest => "frozen_test",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SyntheticErrorKind {
    DiacriticDropOrSwap,
    HomophoneOrConfusion,
    AgreementOrInflection,
    TypoOrTransposition,
    PunctuationOrSpacing,
    WordOrderOrOmission,
}

impl SyntheticErrorKind {
    pub const ALL: [Self; 6] = [
        Self::DiacriticDropOrSwap,
        Self::HomophoneOrConfusion,
        Self::AgreementOrInflection,
        Self::TypoOrTransposition,
        Self::PunctuationOrSpacing,
        Self::WordOrderOrOmission,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DiacriticDropOrSwap => "diacritic_drop_or_swap",
            Self::HomophoneOrConfusion => "homophone_or_confusion",
            Self::AgreementOrInflection => "agreement_or_inflection",
            Self::TypoOrTransposition => "typo_or_transposition",
            Self::PunctuationOrSpacing => "punctuation_or_spacing",
            Self::WordOrderOrOmission => "word_order_or_omission",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageFilter {
    PtBr,
    EnUs,
    All,
}

impl LanguageFilter {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pt" | "pt-br" | "pt_br" => Some(Self::PtBr),
            "en" | "en-us" | "en_us" => Some(Self::EnUs),
            "all" | "both" => Some(Self::All),
            _ => None,
        }
    }

    pub fn matches(self, lang: &str) -> bool {
        match self {
            Self::All => true,
            Self::PtBr => lang.starts_with("pt"),
            Self::EnUs => lang.starts_with("en"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedSentence {
    pub id: String,
    pub lang: String,
    pub register: String,
    pub license: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CorruptionConfig {
    pub seed: u64,
    pub variants_per_sentence: usize,
    pub clean_keep_percent: u8,
    pub max_corruptions_per_sample: usize,
    pub language_filter: LanguageFilter,
}

impl Default for CorruptionConfig {
    fn default() -> Self {
        Self {
            seed: 20_261_201,
            variants_per_sentence: 3,
            clean_keep_percent: 10,
            max_corruptions_per_sample: 2,
            language_filter: LanguageFilter::All,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntheticSample {
    pub id: String,
    pub lang: String,
    pub split: DatasetSplit,
    pub license: String,
    pub clean_text: String,
    pub corrupted_text: String,
    pub error_kinds: Vec<SyntheticErrorKind>,
    pub source_tokens: Vec<String>,
    pub first_pass_tags: Vec<String>,
    pub passes: Vec<AlignmentPass>,
    pub exact_round_trip: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistributionSummary {
    pub total_samples: usize,
    pub clean_keep_samples: usize,
    pub round_trip_failures: usize,
    pub edit_tag_vocab_size: usize,
    pub counts_by_kind: BTreeMap<String, usize>,
    pub counts_by_split: BTreeMap<String, usize>,
    pub counts_by_lang: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntheticDataset {
    pub seed: u64,
    pub frozen_manifest_digest: String,
    pub samples: Vec<SyntheticSample>,
    pub summary: DistributionSummary,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrozenBaselineReport {
    pub frozen_manifest_digest: String,
    pub evaluated_samples: usize,
    pub overall: EditF05Metrics,
    pub by_language: BTreeMap<String, EditF05Metrics>,
}

const PT_SEED_TEXTS: &[(&str, &str)] = &[
    ("tech", "A equipe atualizou o servidor antes do prazo."),
    ("tech", "Você pode revisar o relatório ainda hoje?"),
    ("tech", "Não encontramos falhas graves na versão final."),
    (
        "tech",
        "O sistema também verifica a ortografia rapidamente.",
    ),
    ("tech", "Isso aconteceu faz muitos anos no projeto antigo."),
    ("work", "Ela chegou meio cansada depois da viagem longa."),
    ("work", "Mas ninguém sabia onde estava a chave correta."),
    ("work", "Não sei por que o arquivo sumiu da pasta."),
    ("work", "Trabalhamos à medida que os dados chegam."),
    ("work", "Vamos voltar à tarde para concluir a revisão."),
    ("tech", "Houve poucos atrasos durante a entrega semanal."),
    ("tech", "Os relatórios estão prontos para a reunião geral."),
    (
        "academic",
        "É possível melhorar a clareza desta explicação.",
    ),
    (
        "academic",
        "A análise traz argumentos sólidos sobre o tema.",
    ),
    ("academic", "Um café rápido ajuda antes da leitura técnica."),
    (
        "academic",
        "O código antigo tinha mau desempenho em produção.",
    ),
    ("general", "Eles moram aqui há cinco anos sem problemas."),
    ("general", "Precisamos ir aonde o time se reúne hoje."),
    (
        "general",
        "Senão corrigirmos agora, o erro continuará visível.",
    ),
    (
        "general",
        "A solução é simples, porém exige atenção constante.",
    ),
    (
        "general",
        "Cada pessoa recebeu uma cópia pública do manual.",
    ),
    (
        "work",
        "Os clientes pediram mais detalhes sobre o contrato.",
    ),
    (
        "tech",
        "A documentação explica como instalar o modelo local.",
    ),
    ("tech", "O cache por sentença reduz a latência percebida."),
];

const EN_SEED_TEXTS: &[(&str, &str)] = &[
    ("tech", "We should have checked the server logs earlier."),
    ("tech", "They could have waited for the final release."),
    ("tech", "I would have replied before the meeting started."),
    ("tech", "There are fewer errors in this new release."),
    ("tech", "The engineering team was ready for the launch."),
    ("work", "Their new report will arrive before noon today."),
    (
        "work",
        "You're welcome to review the draft tomorrow morning.",
    ),
    (
        "work",
        "It's important to verify every signature before shipping.",
    ),
    (
        "work",
        "Don't forget to save your local dictionary changes.",
    ),
    (
        "academic",
        "The latency change had a direct effect on users.",
    ),
    (
        "academic",
        "First, check the input size; then run the parser.",
    ),
    ("academic", "We don't want to lose any cached sentences."),
    (
        "general",
        "Your summary is clearer than the previous version.",
    ),
    ("general", "Does this filter work on short messages too?"),
    (
        "general",
        "These benchmarks measure precision better than recall.",
    ),
    ("tech", "Please receive our updated status note by Friday."),
    (
        "tech",
        "Separately, the cache keeps latency under thirty milliseconds.",
    ),
    (
        "work",
        "We reviewed each paragraph because clarity matters most.",
    ),
    (
        "work",
        "The service validates offsets before applying any replacement.",
    ),
    (
        "general",
        "Both languages share a unified suggestion card layout.",
    ),
    (
        "general",
        "Our team prefers short sentences during technical reviews.",
    ),
    (
        "academic",
        "Reliable tools avoid noisy alerts on clean prose.",
    ),
    (
        "tech",
        "Local models stay offline unless the user grants consent.",
    ),
    (
        "tech",
        "This parser isolates punctuation without splitting valid words.",
    ),
];

/// Returns the built-in original clean-room seed sentences (`MIT OR Apache-2.0`).
pub fn builtin_seed_sentences() -> Vec<SeedSentence> {
    let mut seeds = Vec::with_capacity(PT_SEED_TEXTS.len() + EN_SEED_TEXTS.len());
    for (idx, &(register, text)) in PT_SEED_TEXTS.iter().enumerate() {
        seeds.push(SeedSentence {
            id: format!("pt-{idx:03}"),
            lang: "pt-BR".to_owned(),
            register: register.to_owned(),
            license: CLEAN_SEED_LICENSE.to_owned(),
            text: text.to_owned(),
        });
    }
    for (idx, &(register, text)) in EN_SEED_TEXTS.iter().enumerate() {
        seeds.push(SeedSentence {
            id: format!("en-{idx:03}"),
            lang: "en-US".to_owned(),
            register: register.to_owned(),
            license: CLEAN_SEED_LICENSE.to_owned(),
            text: text.to_owned(),
        });
    }
    seeds
}

/// Assigns a deterministic split per `(lang, text)` so train/dev/frozen-test never leak across runs.
pub fn assign_split(lang: &str, text: &str) -> DatasetSplit {
    let bucket = fnv1a_pair(lang, text) % 20;
    if bucket < 14 {
        DatasetSplit::Train
    } else if bucket < 17 {
        DatasetSplit::Dev
    } else {
        DatasetSplit::FrozenTest
    }
}

/// Computes a deterministic hex digest covering every `FrozenTest` seed sentence.
pub fn compute_frozen_manifest_digest(seeds: &[SeedSentence]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for seed in seeds {
        if assign_split(&seed.lang, &seed.text) != DatasetSplit::FrozenTest {
            continue;
        }
        hash = fnv1a_extend(hash, seed.lang.as_bytes());
        hash = fnv1a_extend(hash, b"\n");
        hash = fnv1a_extend(hash, seed.text.as_bytes());
        hash = fnv1a_extend(hash, b"\x00");
    }
    format!("{hash:016x}")
}

/// Generates a deterministic synthetic dataset and extracts aligned GECToR edit tags.
pub fn generate_synthetic_dataset(
    seeds: &[SeedSentence],
    config: &CorruptionConfig,
) -> SyntheticDataset {
    let mut filtered: Vec<SeedSentence> = seeds
        .iter()
        .filter(|s| config.language_filter.matches(&s.lang))
        .cloned()
        .collect();
    if filtered.is_empty() {
        filtered = builtin_seed_sentences();
    }

    let frozen_manifest_digest = compute_frozen_manifest_digest(&filtered);
    let mut rng = SplitMix64::new(config.seed);
    let variants = config.variants_per_sentence.clamp(1, 16);
    let mut samples = Vec::new();
    let mut vocab = BTreeSet::new();
    let mut counts_by_kind = BTreeMap::new();
    let mut counts_by_split = BTreeMap::new();
    let mut counts_by_lang = BTreeMap::new();
    let mut clean_keep_samples = 0usize;
    let mut round_trip_failures = 0usize;

    for seed in &filtered {
        let split = assign_split(&seed.lang, &seed.text);
        for v_idx in 0..variants {
            let keep_clean = config.clean_keep_percent > 0
                && (rng.next_u64() % 100) < u64::from(config.clean_keep_percent);
            let (corrupted, kinds) = if keep_clean {
                (seed.text.clone(), Vec::new())
            } else {
                corrupt_sentence(
                    seed,
                    &mut rng,
                    config.max_corruptions_per_sample.clamp(1, 3),
                )
            };
            if kinds.is_empty() {
                clean_keep_samples += 1;
            }
            let alignment = extract_edit_tags(&corrupted, &seed.text);
            if !alignment.exact_match {
                round_trip_failures += 1;
            }
            let first_pass_tags: Vec<String> = alignment
                .passes
                .first()
                .map(|pass| {
                    pass.tags
                        .iter()
                        .map(|t| {
                            let label = t.as_label();
                            vocab.insert(label.clone());
                            label
                        })
                        .collect()
                })
                .unwrap_or_default();

            for kind in &kinds {
                *counts_by_kind
                    .entry(kind.as_str().to_owned())
                    .or_insert(0usize) += 1;
            }
            *counts_by_split
                .entry(split.as_str().to_owned())
                .or_insert(0usize) += 1;
            *counts_by_lang.entry(seed.lang.clone()).or_insert(0usize) += 1;

            samples.push(SyntheticSample {
                id: format!("{}-v{v_idx}", seed.id),
                lang: seed.lang.clone(),
                split,
                license: seed.license.clone(),
                clean_text: seed.text.clone(),
                corrupted_text: corrupted,
                error_kinds: kinds,
                source_tokens: alignment.source_tokens,
                first_pass_tags,
                passes: alignment.passes,
                exact_round_trip: alignment.exact_match,
            });
        }
    }

    SyntheticDataset {
        seed: config.seed,
        frozen_manifest_digest,
        samples,
        summary: DistributionSummary {
            total_samples: filtered.len() * variants,
            clean_keep_samples,
            round_trip_failures,
            edit_tag_vocab_size: vocab.len(),
            counts_by_kind,
            counts_by_split,
            counts_by_lang,
        },
    }
}

/// Evaluates GrammarCraft's fast deterministic baseline on all `FrozenTest` samples using edit F0.5.
pub fn evaluate_baseline_on_frozen(
    engine: &mut AnalysisEngine,
    dataset: &SyntheticDataset,
) -> FrozenBaselineReport {
    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();
    let goals = WritingGoals::default();

    let mut total_tp = 0usize;
    let mut total_fp = 0usize;
    let mut total_fn = 0usize;
    let mut per_lang_counts: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut evaluated_samples = 0usize;

    for sample in &dataset.samples {
        if sample.split != DatasetSplit::FrozenTest {
            continue;
        }
        evaluated_samples += 1;
        let corrected = apply_fast_baseline(
            engine,
            &sample.corrupted_text,
            &sample.lang,
            goals,
            &dict,
            &ignored,
            &guide,
        );
        let (tp, fp, fn_count) =
            score_edit_pair(&sample.corrupted_text, &corrected, &sample.clean_text);
        total_tp += tp;
        total_fp += fp;
        total_fn += fn_count;

        let entry = per_lang_counts
            .entry(sample.lang.clone())
            .or_insert((0, 0, 0));
        entry.0 += tp;
        entry.1 += fp;
        entry.2 += fn_count;
    }

    let by_language = per_lang_counts
        .into_iter()
        .map(|(lang, (tp, fp, fn_c))| (lang, EditF05Metrics::from_counts(tp, fp, fn_c)))
        .collect();

    FrozenBaselineReport {
        frozen_manifest_digest: dataset.frozen_manifest_digest.clone(),
        evaluated_samples,
        overall: EditF05Metrics::from_counts(total_tp, total_fp, total_fn),
        by_language,
    }
}

fn apply_fast_baseline(
    engine: &mut AnalysisEngine,
    text: &str,
    lang: &str,
    goals: WritingGoals,
    dict: &PersonalDictionary,
    ignored: &IgnoredIssueSet,
    guide: &StyleGuide,
) -> String {
    let mut doc = Document::new();
    if doc.set_text(text).is_err() {
        return text.to_owned();
    }
    let Ok(report) = engine.analyze_fast(&doc, Some(lang), goals, dict, ignored, guide) else {
        return text.to_owned();
    };
    let mut edits: Vec<(usize, usize, String)> = report
        .issues
        .iter()
        .filter_map(|issue| {
            let first = issue.replacements.first()?;
            Some((issue.span.start(), issue.span.end(), first.text.clone()))
        })
        .collect();
    edits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));

    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for (start, end, rep) in edits {
        if start < cursor || end > text.len() {
            continue;
        }
        if let Some(prefix) = text.get(cursor..start) {
            out.push_str(prefix);
            out.push_str(&rep);
            cursor = end;
        }
    }
    if let Some(tail) = text.get(cursor..) {
        out.push_str(tail);
    }
    out
}

fn corrupt_sentence(
    seed: &SeedSentence,
    rng: &mut SplitMix64,
    max_ops: usize,
) -> (String, Vec<SyntheticErrorKind>) {
    let is_pt = seed.lang.starts_with("pt");
    let mut current = seed.text.clone();
    let mut applied_kinds = Vec::new();
    let target_ops = 1 + (rng.next_u64() as usize % max_ops);

    for _ in 0..target_ops {
        let preferred = pick_weighted_kind(is_pt, rng);
        let mut rotated = Vec::with_capacity(6);
        rotated.push(preferred);
        for candidate in SyntheticErrorKind::ALL {
            if candidate != preferred {
                rotated.push(candidate);
            }
        }
        for kind in rotated {
            if let Some(next) = apply_synthetic_noise(&current, is_pt, kind, rng)
                && next != current
            {
                current = next;
                applied_kinds.push(kind);
                break;
            }
        }
    }
    (current, applied_kinds)
}

fn pick_weighted_kind(is_pt: bool, rng: &mut SplitMix64) -> SyntheticErrorKind {
    let roll = rng.next_u64() % 100;
    if is_pt {
        match roll {
            0..=21 => SyntheticErrorKind::DiacriticDropOrSwap,
            22..=39 => SyntheticErrorKind::HomophoneOrConfusion,
            40..=59 => SyntheticErrorKind::AgreementOrInflection,
            60..=79 => SyntheticErrorKind::TypoOrTransposition,
            80..=91 => SyntheticErrorKind::PunctuationOrSpacing,
            _ => SyntheticErrorKind::WordOrderOrOmission,
        }
    } else {
        match roll {
            0..=3 => SyntheticErrorKind::DiacriticDropOrSwap,
            4..=25 => SyntheticErrorKind::HomophoneOrConfusion,
            26..=49 => SyntheticErrorKind::AgreementOrInflection,
            50..=73 => SyntheticErrorKind::TypoOrTransposition,
            74..=89 => SyntheticErrorKind::PunctuationOrSpacing,
            _ => SyntheticErrorKind::WordOrderOrOmission,
        }
    }
}

fn apply_synthetic_noise(
    text: &str,
    is_pt: bool,
    kind: SyntheticErrorKind,
    rng: &mut SplitMix64,
) -> Option<String> {
    match kind {
        SyntheticErrorKind::DiacriticDropOrSwap => inject_diacritic_noise(text, is_pt),
        SyntheticErrorKind::HomophoneOrConfusion => inject_homophone_noise(text, is_pt),
        SyntheticErrorKind::AgreementOrInflection => inject_agreement_noise(text, is_pt),
        SyntheticErrorKind::TypoOrTransposition => inject_typo_noise(text, rng),
        SyntheticErrorKind::PunctuationOrSpacing => inject_punctuation_noise(text, is_pt),
        SyntheticErrorKind::WordOrderOrOmission => inject_omission_or_dup_noise(text, rng),
    }
}

fn inject_diacritic_noise(text: &str, is_pt: bool) -> Option<String> {
    if is_pt {
        const PAIRS: &[(&str, &str)] = &[
            ("Você", "Voce"),
            ("você", "voce"),
            ("Não", "Nao"),
            ("não", "nao"),
            ("também", "tambem"),
            ("à medida que", "a medida que"),
            ("à tarde", "a tarde"),
            ("possível", "possivel"),
            ("pública", "publica"),
            ("sólidos", "solidos"),
            ("rápido", "rapido"),
            ("café", "cafe"),
            ("código", "codigo"),
            ("revisão", "revisao"),
            ("cópia", "copia"),
            ("versão", "versao"),
            ("técnica", "tecnica"),
            ("ninguém", "ninguem"),
            ("porém", "porem"),
            ("latência", "latencia"),
            ("reunião", "reuniao"),
            ("atenção", "atencao"),
            ("explicação", "explicacao"),
            ("análise", "analise"),
            ("documentação", "documentacao"),
        ];
        return replace_first_matching_pair(text, PAIRS);
    }
    None
}

fn inject_homophone_noise(text: &str, is_pt: bool) -> Option<String> {
    const PT_PAIRS: &[(&str, &str)] = &[
        ("Mas ", "Mais "),
        (" mas ", " mais "),
        (" onde ", " aonde "),
        (" aonde ", " onde "),
        (" por que ", " porque "),
        (" há ", " a "),
        (" traz ", " trás "),
        (" mau ", " mal "),
        ("Senão ", "Se não "),
    ];
    const EN_PAIRS: &[(&str, &str)] = &[
        ("Their ", "There "),
        (" their ", " there "),
        ("You're ", "Your "),
        ("Your ", "You're "),
        ("It's ", "Its "),
        (" than ", " then "),
        (" then ", " than "),
        (" effect ", " affect "),
        (" lose ", " loose "),
    ];
    replace_first_matching_pair(text, if is_pt { PT_PAIRS } else { EN_PAIRS })
}

fn inject_agreement_noise(text: &str, is_pt: bool) -> Option<String> {
    const PT_PAIRS: &[(&str, &str)] = &[
        ("faz muitos anos", "fazem muitos anos"),
        ("meio cansada", "meia cansada"),
        ("Houve poucos atrasos", "Houveram poucos atrasos"),
        ("Os relatórios estão", "Os relatórios está"),
        ("Os clientes pediram", "Os clientes pediu"),
        ("a gente", "agente"),
    ];
    const EN_PAIRS: &[(&str, &str)] = &[
        ("should have", "should of"),
        ("could have", "could of"),
        ("would have", "would of"),
        ("fewer errors", "less errors"),
        ("team was ", "team were "),
        ("Does this", "Do this"),
        ("benchmarks measure", "benchmarks measures"),
    ];
    replace_first_matching_pair(text, if is_pt { PT_PAIRS } else { EN_PAIRS })
}

fn inject_typo_noise(text: &str, rng: &mut SplitMix64) -> Option<String> {
    let tokens = tokenize_gector(text);
    let candidates: Vec<_> = tokens
        .iter()
        .filter(|tok| {
            tok.text.chars().count() >= 5 && tok.text.chars().all(|ch| ch.is_ascii_alphabetic())
        })
        .collect();
    let picked = *candidates.get(rng.next_u64() as usize % candidates.len().max(1))?;
    let swapped = swap_middle_chars(&picked.text)?;
    let mut out = String::with_capacity(text.len());
    out.push_str(text.get(..picked.byte_start)?);
    out.push_str(&swapped);
    out.push_str(text.get(picked.byte_end..)?);
    Some(out)
}

fn swap_middle_chars(word: &str) -> Option<String> {
    let mut chars: Vec<char> = word.chars().collect();
    if chars.len() < 4 {
        return None;
    }
    let idx = chars.len() / 2 - 1;
    if chars[idx] == chars[idx + 1] {
        return None;
    }
    chars.swap(idx, idx + 1);
    Some(chars.into_iter().collect())
}

fn inject_punctuation_noise(text: &str, is_pt: bool) -> Option<String> {
    const COMMON_PUNCT: &[(&str, &str)] = &[
        ("Don't ", "Dont "),
        (" don't ", " dont "),
        ("You're ", "Youre "),
        ("It's ", "Its "),
    ];
    if !is_pt && let Some(hit) = replace_first_matching_pair(text, COMMON_PUNCT) {
        return Some(hit);
    }
    if let Some(pos) = text.rfind('.')
        && pos > 0
        && text.as_bytes().get(pos - 1) != Some(&b' ')
    {
        let mut out = String::with_capacity(text.len() + 1);
        out.push_str(text.get(..pos)?);
        out.push(' ');
        out.push_str(text.get(pos..)?);
        return Some(out);
    }
    if let Some(first) = text.chars().next()
        && first.is_uppercase()
        && let Some(rest) = text.get(first.len_utf8()..)
    {
        let mut out = String::with_capacity(text.len());
        for ch in first.to_lowercase() {
            out.push(ch);
        }
        out.push_str(rest);
        return Some(out);
    }
    None
}

fn inject_omission_or_dup_noise(text: &str, rng: &mut SplitMix64) -> Option<String> {
    let tokens = tokenize_gector(text);
    let words: Vec<_> = tokens
        .iter()
        .filter(|tok| tok.text.chars().all(char::is_alphabetic) && tok.text.len() >= 2)
        .collect();
    if words.len() < 3 {
        return None;
    }
    let target = *words.get(1 + (rng.next_u64() as usize % (words.len() - 2)))?;
    let mut out = String::with_capacity(text.len() + target.text.len() + 1);
    out.push_str(text.get(..target.byte_end)?);
    out.push(' ');
    out.push_str(&target.text.to_lowercase());
    out.push_str(text.get(target.byte_end..)?);
    Some(out)
}

fn replace_first_matching_pair(text: &str, pairs: &[(&str, &str)]) -> Option<String> {
    for &(clean, corrupt) in pairs {
        if let Some(idx) = text.find(clean) {
            let mut out = String::with_capacity(text.len() + corrupt.len());
            out.push_str(text.get(..idx)?);
            out.push_str(corrupt);
            out.push_str(text.get(idx + clean.len()..)?);
            return Some(out);
        }
    }
    None
}

fn fnv1a_pair(a: &str, b: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash = fnv1a_extend(hash, a.as_bytes());
    hash = fnv1a_extend(hash, b"\x00");
    fnv1a_extend(hash, b.as_bytes())
}

fn fnv1a_extend(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}
