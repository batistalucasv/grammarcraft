//! Clean-room token-level edit tagging and edit-based F0.5 scoring.
//!
//! Design references (open scientific literature, clean-room implementation):
//! - Omelianchuk et al. (2020), *GECToR – Grammatical Error Correction: Tag, Not Rewrite*
//!   (ACL BEA Workshop 2020): iterative sequence-tagging edit space (`$KEEP`, `$DELETE`,
//!   `$APPEND_t`, `$REPLACE_t`, and deterministic `$TRANSFORM_*` g-transformations) anchored
//!   to `$START` + tokenized source tokens.
//! - Bryant et al. (2017), *Automatic Annotation and Evaluation of Error Types for Grammatical
//!   Error Correction* (ERRANT, ACL 2017): minimal token-span edit extraction for F0.5 scoring.

use std::fmt;

/// Synthetic root token allowing insertions before the first source token (`$START`).
pub const START_TOKEN: &str = "$START";

/// Maximum tokens accepted per side by the DP aligner (bounds O(N*M) work on hostile input).
pub const MAX_EDIT_TAG_TOKENS: usize = 256;

/// Maximum iterative passes during GECToR edit-tag extraction.
pub const MAX_ALIGNMENT_PASSES: usize = 4;

/// A single surface token in a sentence with UTF-8 byte and Unicode scalar offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GectorToken {
    pub text: String,
    pub byte_start: usize,
    pub byte_end: usize,
    pub char_start: usize,
    pub char_end: usize,
}

/// Deterministic morphological / casing transform tag (`$TRANSFORM_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GectorTransform {
    CaseCapital,
    CaseLower,
    CaseUpper,
    SuffixAddS,
    SuffixDropS,
    SuffixAddEs,
    SuffixDropEs,
    SuffixAddEd,
    SuffixDropEd,
    SuffixAddIng,
    SuffixDropIng,
    PtPluralAo,
    PtSingularAo,
    PtPluralL,
    PtVerb3Pl,
    PtAddM,
    PtDropM,
    PtAddCrasis,
    PtDropCrasis,
}

impl GectorTransform {
    pub const ALL: [Self; 19] = [
        Self::CaseCapital,
        Self::CaseLower,
        Self::CaseUpper,
        Self::SuffixAddS,
        Self::SuffixDropS,
        Self::SuffixAddEs,
        Self::SuffixDropEs,
        Self::SuffixAddEd,
        Self::SuffixDropEd,
        Self::SuffixAddIng,
        Self::SuffixDropIng,
        Self::PtPluralAo,
        Self::PtSingularAo,
        Self::PtPluralL,
        Self::PtVerb3Pl,
        Self::PtAddM,
        Self::PtDropM,
        Self::PtAddCrasis,
        Self::PtDropCrasis,
    ];

    pub const fn as_label(self) -> &'static str {
        match self {
            Self::CaseCapital => "$TRANSFORM_CASE_CAPITAL",
            Self::CaseLower => "$TRANSFORM_CASE_LOWER",
            Self::CaseUpper => "$TRANSFORM_CASE_UPPER",
            Self::SuffixAddS => "$TRANSFORM_SUFFIX_ADD_S",
            Self::SuffixDropS => "$TRANSFORM_SUFFIX_DROP_S",
            Self::SuffixAddEs => "$TRANSFORM_SUFFIX_ADD_ES",
            Self::SuffixDropEs => "$TRANSFORM_SUFFIX_DROP_ES",
            Self::SuffixAddEd => "$TRANSFORM_SUFFIX_ADD_ED",
            Self::SuffixDropEd => "$TRANSFORM_SUFFIX_DROP_ED",
            Self::SuffixAddIng => "$TRANSFORM_SUFFIX_ADD_ING",
            Self::SuffixDropIng => "$TRANSFORM_SUFFIX_DROP_ING",
            Self::PtPluralAo => "$TRANSFORM_PT_PLURAL_AO",
            Self::PtSingularAo => "$TRANSFORM_PT_SINGULAR_AO",
            Self::PtPluralL => "$TRANSFORM_PT_PLURAL_L",
            Self::PtVerb3Pl => "$TRANSFORM_PT_VERB_3PL",
            Self::PtAddM => "$TRANSFORM_PT_ADD_M",
            Self::PtDropM => "$TRANSFORM_PT_DROP_M",
            Self::PtAddCrasis => "$TRANSFORM_PT_ADD_CRASIS",
            Self::PtDropCrasis => "$TRANSFORM_PT_DROP_CRASIS",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|variant| variant.as_label() == raw)
    }

    /// Applies the transform deterministically; returns `None` if the token does not qualify.
    pub fn apply(self, token: &str) -> Option<String> {
        if token.is_empty() {
            return None;
        }
        match self {
            Self::CaseCapital => capitalize_token(token),
            Self::CaseLower => Some(token.to_lowercase()),
            Self::CaseUpper => Some(token.to_uppercase()),
            Self::SuffixAddS => append_alpha_suffix(token, "s"),
            Self::SuffixDropS => strip_alpha_suffix(token, "s"),
            Self::SuffixAddEs => append_alpha_suffix(token, "es"),
            Self::SuffixDropEs => strip_alpha_suffix(token, "es"),
            Self::SuffixAddEd => append_alpha_suffix(token, "ed"),
            Self::SuffixDropEd => strip_alpha_suffix(token, "ed"),
            Self::SuffixAddIng => append_alpha_suffix(token, "ing"),
            Self::SuffixDropIng => strip_alpha_suffix(token, "ing"),
            Self::PtPluralAo => pt_replace_suffix(token, "ão", "ões"),
            Self::PtSingularAo => pt_replace_suffix(token, "ões", "ão"),
            Self::PtPluralL => pt_plural_l(token),
            Self::PtVerb3Pl => pt_verb_3pl(token),
            Self::PtAddM => append_alpha_suffix(token, "m"),
            Self::PtDropM => strip_alpha_suffix(token, "m"),
            Self::PtAddCrasis => pt_toggle_crasis(token, true),
            Self::PtDropCrasis => pt_toggle_crasis(token, false),
        }
    }
}

fn match_token_case(source: &str, lower_target: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    if chars.len() > 1 && chars.iter().all(|c| !c.is_alphabetic() || c.is_uppercase()) {
        return lower_target.to_uppercase();
    }
    if chars.first().is_some_and(|c| c.is_uppercase()) {
        let mut tchars = lower_target.chars();
        if let Some(first) = tchars.next() {
            let mut out = String::new();
            for ch in first.to_uppercase() {
                out.push(ch);
            }
            out.push_str(tchars.as_str());
            return out;
        }
    }
    lower_target.to_owned()
}

fn pt_replace_suffix(token: &str, from: &str, to: &str) -> Option<String> {
    if !token.chars().all(char::is_alphabetic) {
        return None;
    }
    let low = token.to_lowercase();
    let stem = low.strip_suffix(from)?;
    if stem.is_empty() {
        return None;
    }
    Some(match_token_case(token, &format!("{stem}{to}")))
}

fn pt_plural_l(token: &str) -> Option<String> {
    if !token.chars().all(char::is_alphabetic) {
        return None;
    }
    let low = token.to_lowercase();
    for (from, to) in [("al", "ais"), ("el", "eis"), ("ol", "ois"), ("ul", "uis")] {
        if let Some(stem) = low.strip_suffix(from)
            && !stem.is_empty()
        {
            return Some(match_token_case(token, &format!("{stem}{to}")));
        }
    }
    None
}

fn pt_verb_3pl(token: &str) -> Option<String> {
    if !token.chars().all(char::is_alphabetic) {
        return None;
    }
    let low = token.to_lowercase();
    for (from, to) in [("ou", "aram"), ("eu", "eram"), ("iu", "iram")] {
        if let Some(stem) = low.strip_suffix(from)
            && stem.chars().count() >= 2
        {
            return Some(match_token_case(token, &format!("{stem}{to}")));
        }
    }
    None
}

fn pt_toggle_crasis(token: &str, add: bool) -> Option<String> {
    let low = token.to_lowercase();
    let pairs = [
        ("a", "à"),
        ("as", "às"),
        ("aquele", "àquele"),
        ("aquela", "àquela"),
        ("aqueles", "àqueles"),
        ("aquelas", "àquelas"),
        ("aquilo", "àquilo"),
    ];
    for (plain, crasis) in pairs {
        if add && low == plain {
            return Some(match_token_case(token, crasis));
        }
        if !add && low == crasis {
            return Some(match_token_case(token, plain));
        }
    }
    None
}

fn capitalize_token(token: &str) -> Option<String> {
    let mut chars = token.chars();
    let first = chars.next()?;
    if !first.is_alphabetic() {
        return None;
    }
    let mut out = String::new();
    for ch in first.to_uppercase() {
        out.push(ch);
    }
    for ch in chars.flat_map(char::to_lowercase) {
        out.push(ch);
    }
    Some(out)
}

fn append_alpha_suffix(token: &str, suffix: &str) -> Option<String> {
    if !token.chars().all(char::is_alphabetic) {
        return None;
    }
    Some(format!("{token}{suffix}"))
}

fn strip_alpha_suffix(token: &str, suffix: &str) -> Option<String> {
    if token.len() <= suffix.len() || !token.chars().all(char::is_alphabetic) {
        return None;
    }
    token.strip_suffix(suffix).map(str::to_owned)
}

/// Token-level edit tag aligned to a single token slot (`$START` or source token).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GectorEditTag {
    Keep,
    Delete,
    Append(String),
    Replace(String),
    Transform(GectorTransform),
}

impl GectorEditTag {
    pub fn as_label(&self) -> String {
        match self {
            Self::Keep => "$KEEP".to_owned(),
            Self::Delete => "$DELETE".to_owned(),
            Self::Append(tok) => format!("$APPEND_{tok}"),
            Self::Replace(tok) => format!("$REPLACE_{tok}"),
            Self::Transform(tr) => tr.as_label().to_owned(),
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        if raw == "$KEEP" {
            return Some(Self::Keep);
        }
        if raw == "$DELETE" {
            return Some(Self::Delete);
        }
        if let Some(tok) = raw.strip_prefix("$APPEND_") {
            return (!tok.is_empty()).then(|| Self::Append(tok.to_owned()));
        }
        if let Some(tok) = raw.strip_prefix("$REPLACE_") {
            return (!tok.is_empty()).then(|| Self::Replace(tok.to_owned()));
        }
        GectorTransform::parse(raw).map(Self::Transform)
    }

    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

impl fmt::Display for GectorEditTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_label())
    }
}

/// One aligned pass over `$START` + `source_tokens` (`tags.len() == source_tokens.len() + 1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlignmentPass {
    pub source_tokens: Vec<String>,
    pub tags: Vec<GectorEditTag>,
}

/// Result of multi-pass alignment between source and target text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlignmentResult {
    pub source_tokens: Vec<String>,
    pub target_tokens: Vec<String>,
    pub passes: Vec<AlignmentPass>,
    pub reconstructed: String,
    pub exact_match: bool,
}

/// Contiguous token-level edit span for ERRANT-style F0.5 evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EditSpan {
    pub start_tok: usize,
    pub end_tok: usize,
    pub replacement: Vec<String>,
}

/// Edit-based Precision / Recall / F0.5 counters.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct EditF05Metrics {
    pub tp: usize,
    pub fp: usize,
    pub fn_count: usize,
    pub precision: f64,
    pub recall: f64,
    pub f05: f64,
}

impl EditF05Metrics {
    pub fn from_counts(tp: usize, fp: usize, fn_count: usize) -> Self {
        let precision = if tp + fp == 0 {
            1.0
        } else {
            tp as f64 / (tp + fp) as f64
        };
        let recall = if tp + fn_count == 0 {
            1.0
        } else {
            tp as f64 / (tp + fn_count) as f64
        };
        let denom = 0.25 * precision + recall;
        let f05 = if denom == 0.0 {
            0.0
        } else {
            (1.25 * precision * recall) / denom
        };
        Self {
            tp,
            fp,
            fn_count,
            precision,
            recall,
            f05,
        }
    }
}

/// Tokenizes text cleanly into words (keeping internal `-` and `'`) and standalone punctuation.
pub fn tokenize_gector(text: &str) -> Vec<GectorToken> {
    let mut tokens = Vec::new();
    let mut byte_idx = 0usize;
    let mut char_idx = 0usize;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let total_chars = chars.len();

    while char_idx < total_chars {
        let (b_start, ch) = chars[char_idx];
        if ch.is_whitespace() {
            byte_idx = b_start + ch.len_utf8();
            char_idx += 1;
            continue;
        }
        if is_word_core(ch) {
            let start_c = char_idx;
            let start_b = b_start;
            char_idx += 1;
            while char_idx < total_chars {
                let next_ch = chars[char_idx].1;
                if is_word_core(next_ch) {
                    char_idx += 1;
                    continue;
                }
                if is_internal_joiner(next_ch)
                    && char_idx + 1 < total_chars
                    && is_word_core(chars[char_idx + 1].1)
                {
                    char_idx += 1;
                    continue;
                }
                break;
            }
            let end_b = chars
                .get(char_idx)
                .map_or(text.len(), |(next_b, _)| *next_b);
            if let Some(slice) = text.get(start_b..end_b) {
                tokens.push(GectorToken {
                    text: slice.to_owned(),
                    byte_start: start_b,
                    byte_end: end_b,
                    char_start: start_c,
                    char_end: char_idx,
                });
            }
            byte_idx = end_b;
            continue;
        }

        let end_b = b_start + ch.len_utf8();
        if let Some(slice) = text.get(b_start..end_b) {
            tokens.push(GectorToken {
                text: slice.to_owned(),
                byte_start: b_start,
                byte_end: end_b,
                char_start: char_idx,
                char_end: char_idx + 1,
            });
        }
        byte_idx = end_b;
        char_idx += 1;
    }
    let _ = byte_idx;
    tokens
}

fn is_word_core(ch: char) -> bool {
    ch.is_alphanumeric()
}

fn is_internal_joiner(ch: char) -> bool {
    matches!(ch, '\'' | '\u{2019}' | '-')
}

/// Reconstructs surface text cleanly from a sequence of GECToR tokens.
pub fn detokenize_gector(tokens: &[String]) -> String {
    let mut out = String::new();
    let mut open_double_quote = false;
    for tok in tokens {
        if out.is_empty() {
            if tok == "\"" {
                open_double_quote = true;
            }
            out.push_str(tok);
            continue;
        }
        let prev_char = out.chars().last();
        let no_space_after_prev = matches!(prev_char, Some('(' | '[' | '{' | '¿' | '¡' | '«'))
            || (prev_char == Some('"') && open_double_quote);
        let is_closing_quote = tok == "\"" && open_double_quote;
        if tok == "\"" {
            open_double_quote = !open_double_quote;
        }
        let no_space_before_cur = is_closing_quote
            || matches!(
                tok.as_str(),
                "." | "," | ";" | ":" | "!" | "?" | ")" | "]" | "}" | "%" | "…" | "»"
            )
            || tok.starts_with('\'')
            || tok.starts_with('\u{2019}');
        if !no_space_after_prev && !no_space_before_cur {
            out.push(' ');
        }
        out.push_str(tok);
    }
    out
}

/// Applies one sequence-tagging pass (`tags.len() == source_tokens.len() + 1`, with slot 0 = `$START`).
pub fn apply_edit_pass(source_tokens: &[String], tags: &[GectorEditTag]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(GectorEditTag::Append(tok)) = tags.first() {
        out.push(tok.clone());
    }
    for (idx, src_tok) in source_tokens.iter().enumerate() {
        match tags.get(idx + 1) {
            None | Some(GectorEditTag::Keep) => out.push(src_tok.clone()),
            Some(GectorEditTag::Delete) => {}
            Some(GectorEditTag::Replace(rep)) => out.push(rep.clone()),
            Some(GectorEditTag::Append(ins)) => {
                out.push(src_tok.clone());
                out.push(ins.clone());
            }
            Some(GectorEditTag::Transform(tr)) => {
                if let Some(transformed) = tr.apply(src_tok) {
                    out.push(transformed);
                } else {
                    out.push(src_tok.clone());
                }
            }
        }
    }
    out
}

/// Applies multiple GECToR passes sequentially and detokenizes the final token stream.
pub fn apply_edit_passes(source: &str, passes: &[AlignmentPass]) -> String {
    let mut current: Vec<String> = tokenize_gector(source)
        .into_iter()
        .map(|t| t.text)
        .collect();
    for pass in passes {
        current = apply_edit_pass(&current, &pass.tags);
    }
    detokenize_gector(&current)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AlignOp {
    Match,
    Substitute,
    Delete,
    Insert,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OpStep {
    op: AlignOp,
    src_idx: usize,
    tgt_idx: usize,
}

fn align_tokens(src: &[String], tgt: &[String]) -> Vec<OpStep> {
    let n = src.len().min(MAX_EDIT_TAG_TOKENS);
    let m = tgt.len().min(MAX_EDIT_TAG_TOKENS);
    let cols = m + 1;
    let mut dp = vec![0u32; (n + 1) * cols];

    for (i, _) in (0..=n).enumerate() {
        dp[i * cols] = (i as u32) * 10;
    }
    for (j, _) in (0..=m).enumerate() {
        dp[j] = (j as u32) * 10;
    }

    for i in 1..=n {
        for j in 1..=m {
            let sub_cost = if src[i - 1] == tgt[j - 1] {
                0
            } else {
                substitution_penalty(&src[i - 1], &tgt[j - 1])
            };
            let diag = dp[(i - 1) * cols + (j - 1)].saturating_add(sub_cost);
            let del = dp[(i - 1) * cols + j].saturating_add(10);
            let ins = dp[i * cols + (j - 1)].saturating_add(10);
            dp[i * cols + j] = diag.min(del).min(ins);
        }
    }

    let mut steps = Vec::new();
    let mut i = n;
    let mut j = m;
    while i > 0 || j > 0 {
        if i > 0 && j > 0 {
            let sub_cost = if src[i - 1] == tgt[j - 1] {
                0
            } else {
                substitution_penalty(&src[i - 1], &tgt[j - 1])
            };
            let diag = dp[(i - 1) * cols + (j - 1)].saturating_add(sub_cost);
            if dp[i * cols + j] == diag {
                steps.push(OpStep {
                    op: if sub_cost == 0 {
                        AlignOp::Match
                    } else {
                        AlignOp::Substitute
                    },
                    src_idx: i - 1,
                    tgt_idx: j - 1,
                });
                i -= 1;
                j -= 1;
                continue;
            }
        }
        if i > 0 && dp[i * cols + j] == dp[(i - 1) * cols + j].saturating_add(10) {
            steps.push(OpStep {
                op: AlignOp::Delete,
                src_idx: i - 1,
                tgt_idx: j,
            });
            i -= 1;
        } else if j > 0 {
            steps.push(OpStep {
                op: AlignOp::Insert,
                src_idx: i,
                tgt_idx: j - 1,
            });
            j -= 1;
        } else {
            break;
        }
    }
    steps.reverse();
    steps
}

fn substitution_penalty(a: &str, b: &str) -> u32 {
    if a.eq_ignore_ascii_case(b) {
        return 4;
    }
    let a_first = a.chars().next();
    let b_first = b.chars().next();
    if a_first == b_first { 8 } else { 11 }
}

/// Infers a canonical tag replacing `src_tok` with `tgt_tok` (transform if exact & lossless, else `$REPLACE_`).
pub fn infer_replace_or_transform_tag(src_tok: &str, tgt_tok: &str) -> GectorEditTag {
    if src_tok == tgt_tok {
        return GectorEditTag::Keep;
    }
    for tr in GectorTransform::ALL {
        if tr.apply(src_tok).as_deref() == Some(tgt_tok) {
            return GectorEditTag::Transform(tr);
        }
    }
    GectorEditTag::Replace(tgt_tok.to_owned())
}

/// Extracts single-pass or iterative GECToR edit tags transforming `source` into `target`.
pub fn extract_edit_tags(source: &str, target: &str) -> AlignmentResult {
    let source_tokens: Vec<String> = tokenize_gector(source)
        .into_iter()
        .map(|t| t.text)
        .collect();
    let target_tokens: Vec<String> = tokenize_gector(target)
        .into_iter()
        .map(|t| t.text)
        .collect();

    let mut passes = Vec::new();
    let mut current = source_tokens.clone();

    for _ in 0..MAX_ALIGNMENT_PASSES {
        if current == target_tokens {
            break;
        }
        let pass_tags = build_single_pass_tags(&current, &target_tokens);
        let next = apply_edit_pass(&current, &pass_tags);
        let made_progress = next != current;
        passes.push(AlignmentPass {
            source_tokens: current,
            tags: pass_tags,
        });
        current = next;
        if !made_progress {
            break;
        }
    }

    if passes.is_empty() {
        passes.push(AlignmentPass {
            source_tokens: source_tokens.clone(),
            tags: vec![GectorEditTag::Keep; source_tokens.len() + 1],
        });
    }

    let reconstructed = detokenize_gector(&current);
    let exact_match = current == target_tokens;
    AlignmentResult {
        source_tokens,
        target_tokens,
        passes,
        reconstructed,
        exact_match,
    }
}

fn build_single_pass_tags(src: &[String], tgt: &[String]) -> Vec<GectorEditTag> {
    let steps = align_tokens(src, tgt);
    let mut tags = vec![GectorEditTag::Keep; src.len() + 1];
    let mut last_anchor = 0usize;

    for step in steps {
        match step.op {
            AlignOp::Match => {
                last_anchor = step.src_idx + 1;
            }
            AlignOp::Substitute => {
                let slot = step.src_idx + 1;
                if let (Some(src_tok), Some(tgt_tok)) =
                    (src.get(step.src_idx), tgt.get(step.tgt_idx))
                {
                    tags[slot] = infer_replace_or_transform_tag(src_tok, tgt_tok);
                }
                last_anchor = slot;
            }
            AlignOp::Delete => {
                let slot = step.src_idx + 1;
                tags[slot] = GectorEditTag::Delete;
                last_anchor = step.src_idx;
            }
            AlignOp::Insert => {
                if let Some(tgt_tok) = tgt.get(step.tgt_idx)
                    && matches!(tags.get(last_anchor), Some(GectorEditTag::Keep))
                {
                    tags[last_anchor] = GectorEditTag::Append(tgt_tok.clone());
                }
            }
        }
    }
    tags
}

/// Extracts minimal contiguous token edit spans between `source` and `corrected`.
pub fn extract_edit_spans(source: &str, corrected: &str) -> Vec<EditSpan> {
    let src: Vec<String> = tokenize_gector(source)
        .into_iter()
        .map(|t| t.text)
        .collect();
    let tgt: Vec<String> = tokenize_gector(corrected)
        .into_iter()
        .map(|t| t.text)
        .collect();
    let steps = align_tokens(&src, &tgt);

    let mut spans = Vec::new();
    let mut pending: Option<(usize, usize, Vec<String>)> = None;

    for step in steps {
        let Some((s_start, s_end, added)) = step_edit_delta(&step, &tgt) else {
            if let Some((start_tok, end_tok, replacement)) = pending.take() {
                spans.push(EditSpan {
                    start_tok,
                    end_tok,
                    replacement,
                });
            }
            continue;
        };
        match &mut pending {
            Some((_, cur_end, rep)) => {
                *cur_end = (*cur_end).max(s_end);
                rep.extend(added);
            }
            None => {
                pending = Some((s_start, s_end, added));
            }
        }
    }
    if let Some((start_tok, end_tok, replacement)) = pending {
        spans.push(EditSpan {
            start_tok,
            end_tok,
            replacement,
        });
    }
    spans
}

fn step_edit_delta(step: &OpStep, tgt: &[String]) -> Option<(usize, usize, Vec<String>)> {
    match step.op {
        AlignOp::Match => None,
        AlignOp::Substitute => Some((
            step.src_idx,
            step.src_idx + 1,
            tgt.get(step.tgt_idx).cloned().into_iter().collect(),
        )),
        AlignOp::Delete => Some((step.src_idx, step.src_idx + 1, Vec::new())),
        AlignOp::Insert => Some((
            step.src_idx,
            step.src_idx,
            tgt.get(step.tgt_idx).cloned().into_iter().collect(),
        )),
    }
}

/// Computes edit-based `(tp, fp, fn)` counts comparing `hypothesis` edits against `reference` edits.
pub fn score_edit_pair(source: &str, hypothesis: &str, reference: &str) -> (usize, usize, usize) {
    let hyp_edits = extract_edit_spans(source, hypothesis);
    let ref_edits = extract_edit_spans(source, reference);
    let mut matched = vec![false; ref_edits.len()];
    let mut tp = 0usize;

    for hyp in &hyp_edits {
        if let Some(idx) = ref_edits
            .iter()
            .enumerate()
            .position(|(idx, r)| !matched[idx] && r == hyp)
        {
            matched[idx] = true;
            tp += 1;
        }
    }
    let fp = hyp_edits.len().saturating_sub(tp);
    let fn_count = ref_edits.len().saturating_sub(tp);
    (tp, fp, fn_count)
}

#[cfg(test)]
mod pt_transform_tests {
    use super::{GectorEditTag, GectorTransform};

    #[test]
    fn pt_morphological_transforms_roundtrip_and_preserve_case() {
        assert_eq!(
            GectorTransform::PtPluralAo.apply("ação").as_deref(),
            Some("ações")
        );
        assert_eq!(
            GectorTransform::PtPluralAo.apply("Lição").as_deref(),
            Some("Lições")
        );
        assert_eq!(
            GectorTransform::PtSingularAo.apply("decisões").as_deref(),
            Some("decisão")
        );
        assert_eq!(
            GectorTransform::PtPluralL.apply("local").as_deref(),
            Some("locais")
        );
        assert_eq!(
            GectorTransform::PtVerb3Pl.apply("entregou").as_deref(),
            Some("entregaram")
        );
        assert_eq!(
            GectorTransform::PtVerb3Pl.apply("vendeu").as_deref(),
            Some("venderam")
        );
        assert_eq!(
            GectorTransform::PtAddM.apply("estava").as_deref(),
            Some("estavam")
        );
        assert_eq!(
            GectorTransform::PtDropM.apply("falam").as_deref(),
            Some("fala")
        );
        assert_eq!(
            GectorTransform::PtAddCrasis.apply("A").as_deref(),
            Some("À")
        );
        assert_eq!(
            GectorTransform::PtDropCrasis.apply("às").as_deref(),
            Some("as")
        );
        assert_eq!(
            GectorEditTag::parse("$TRANSFORM_PT_PLURAL_AO"),
            Some(GectorEditTag::Transform(GectorTransform::PtPluralAo))
        );
    }
}
