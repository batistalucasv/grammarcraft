use grammarcraft_core::IssueSource;

use crate::RawFinding;

fn is_independent_channel(rule_id: &str) -> bool {
    matches!(
        rule_id,
        "clarity.long_sentence"
            | "clarity.monotonous_rhythm"
            | "clarity.repetition"
            | "tone.formality_shift"
            | "grammar.missing_apostrophe"
    ) || rule_id.starts_with("style_guide")
        || rule_id.starts_with("variants.")
}

fn spans_conflict(a: &RawFinding, b: &RawFinding) -> bool {
    if is_independent_channel(a.rule_id) || is_independent_channel(b.rule_id) {
        return a.rule_id == b.rule_id && a.rel_start == b.rel_start && a.rel_end == b.rel_end;
    }
    let src_a = IssueSource::from_rule_id(a.rule_id);
    let src_b = IssueSource::from_rule_id(b.rule_id);
    let same_span = a.rel_start == b.rel_start && a.rel_end == b.rel_end;
    if src_a != src_b {
        if src_a == IssueSource::Model || src_b == IssueSource::Model {
            return a.rel_start < b.rel_end && b.rel_start < a.rel_end;
        }
        return same_span;
    }
    if a.rule_id == b.rule_id && same_span {
        return true;
    }
    // Deduplicate identical-span rule alerts that propose the exact same primary edit
    // (e.g. `proof.double_space` and `proof.grammar` both collapsing `"  "` -> `" "`).
    same_span
        && a.replacements
            .first()
            .zip(b.replacements.first())
            .is_some_and(|(ra, rb)| ra.text == rb.text)
}

fn rank_key(finding: &RawFinding) -> (u8, u8, u8) {
    let source = IssueSource::from_rule_id(finding.rule_id).priority();
    let conf = match finding.confidence {
        grammarcraft_core::Confidence::High => 3,
        grammarcraft_core::Confidence::Medium => 2,
        grammarcraft_core::Confidence::Low => 1,
    };
    // Prefer specific rule IDs (e.g. `proof.double_space`, `proof.space_before_punctuation`)
    // over the generic catch-all `proof.grammar` when both emit the exact same edit.
    let specificity = u8::from(finding.rule_id != "proof.grammar");
    (source, conf, specificity)
}

/// Resolves overlapping edits using deterministic priority (`Spelling > Rule > Model`)
/// and rule confidence, keeping non-conflicting macro-level alerts intact.
pub(crate) fn fuse_findings(mut findings: Vec<RawFinding>) -> Vec<RawFinding> {
    findings.sort_by(|a, b| {
        rank_key(b)
            .cmp(&rank_key(a))
            .then_with(|| (a.rel_start, a.rel_end).cmp(&(b.rel_start, b.rel_end)))
            .then_with(|| a.rule_id.cmp(b.rule_id))
    });

    let mut kept: Vec<RawFinding> = Vec::with_capacity(findings.len());
    for candidate in findings {
        if kept
            .iter()
            .any(|existing| spans_conflict(existing, &candidate))
        {
            continue;
        }
        kept.push(candidate);
    }

    kept.sort_by_key(|f| (f.rel_start, f.rel_end, f.rule_id));
    kept
}
