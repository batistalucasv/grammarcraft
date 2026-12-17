//! Parsers for engine JSON results and small user-input strings.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::state::{ClarityToneItem, ClarityToneView, RewriteSuggestion};

pub(crate) fn parse_snippet_vars(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for pair in raw.split(',') {
        let trimmed = pair.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                map.insert(key.to_owned(), v.trim().to_owned());
            }
        }
    }
    map
}

pub(crate) fn parse_rewrite_proposals(result: &Value) -> Vec<RewriteSuggestion> {
    let Some(items) = result.get("proposals").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let original = item.get("original")?.as_str()?.to_owned();
            let rewritten = item.get("rewritten")?.as_str()?.to_owned();
            let reason = item
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("Clearer phrasing")
                .to_owned();
            let savings_chars = item
                .get("savings_chars")
                .and_then(Value::as_u64)
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or(0);
            let start = usize::try_from(item.get("start")?.as_u64()?).ok()?;
            let end = usize::try_from(item.get("end")?.as_u64()?).ok()?;
            Some(RewriteSuggestion {
                original,
                rewritten,
                reason,
                savings_chars,
                start,
                end,
            })
        })
        .collect()
}

pub(crate) fn parse_clarity_tone_view(
    result: &Value,
    include_regional_variants: bool,
) -> ClarityToneView {
    let language = result
        .get("language")
        .and_then(Value::as_str)
        .unwrap_or("en-US")
        .to_owned();
    let issues = result
        .get("issues")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_clarity_tone_item).collect())
        .unwrap_or_default();
    ClarityToneView {
        language,
        issues,
        include_regional_variants,
    }
}

pub(crate) fn parse_clarity_tone_item(item: &Value) -> Option<ClarityToneItem> {
    let rule_id = item.get("rule_id")?.as_str()?.to_owned();
    let category = item
        .get("category")
        .and_then(Value::as_str)
        .unwrap_or("clarity")
        .to_owned();
    let title = item.get("title")?.as_str()?.to_owned();
    let explanation = item
        .get("explanation")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let excerpt = item
        .get("excerpt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let start = usize::try_from(item.get("start")?.as_u64()?).ok()?;
    let end = usize::try_from(item.get("end")?.as_u64()?).ok()?;
    let replacements = item
        .get("replacements")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|rep| rep.get("text").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Some(ClarityToneItem {
        rule_id,
        category,
        title,
        explanation,
        excerpt,
        start,
        end,
        replacements,
    })
}
