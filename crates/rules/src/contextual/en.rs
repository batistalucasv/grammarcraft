use std::sync::LazyLock;

use super::{ContextualPattern, GuardedPattern, parse_patterns};
use crate::data::EN_CONTEXTUAL_SRC;

/// Plain (unguarded) patterns, loaded from `crates/rules/data/contextual_en.tsv`.
pub(super) static EN_PATTERNS: LazyLock<Vec<ContextualPattern>> =
    LazyLock::new(|| parse_patterns(EN_CONTEXTUAL_SRC));

const EN_WEATHER_NOUN_FOLLOWERS: &[&str] = &[
    "patterns",
    "conditions",
    "forecast",
    "forecasts",
    "report",
    "reports",
    "data",
    "events",
    "alerts",
    "changes",
];

pub(super) const EN_GUARDED_PATTERNS: &[GuardedPattern] = &[
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "willing to except",
            target_sub: "except",
            replacement: "accept",
            title: "Contextual word choice",
            explanation: "Use verb `accept` (agree to) in `willing to accept`.",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: &["from"],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "wonder weather",
            target_sub: "weather",
            replacement: "whether",
            title: "Contextual word choice",
            explanation: "Use conjunction `whether` after `wonder`.",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: EN_WEATHER_NOUN_FOLLOWERS,
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "wondering weather",
            target_sub: "weather",
            replacement: "whether",
            title: "Contextual word choice",
            explanation: "Use conjunction `whether` after `wondering`.",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: EN_WEATHER_NOUN_FOLLOWERS,
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "decide weather",
            target_sub: "weather",
            replacement: "whether",
            title: "Contextual word choice",
            explanation: "Use conjunction `whether` after `decide`.",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: EN_WEATHER_NOUN_FOLLOWERS,
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "deciding weather",
            target_sub: "weather",
            replacement: "whether",
            title: "Contextual word choice",
            explanation: "Use conjunction `whether` after `deciding`.",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: EN_WEATHER_NOUN_FOLLOWERS,
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "unsure weather",
            target_sub: "weather",
            replacement: "whether",
            title: "Contextual word choice",
            explanation: "Use conjunction `whether` after `unsure`.",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: EN_WEATHER_NOUN_FOLLOWERS,
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "uncertain weather",
            target_sub: "weather",
            replacement: "whether",
            title: "Contextual word choice",
            explanation: "Use conjunction `whether` after `uncertain`.",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: EN_WEATHER_NOUN_FOLLOWERS,
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "know weather",
            target_sub: "weather",
            replacement: "whether",
            title: "Contextual word choice",
            explanation: "Use conjunction `whether` after `know`.",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: EN_WEATHER_NOUN_FOLLOWERS,
    },
];
