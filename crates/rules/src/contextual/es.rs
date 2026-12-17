use std::sync::LazyLock;

use super::{ContextualPattern, GuardedPattern, parse_patterns};
use crate::data::ES_CONTEXTUAL_SRC;

/// Plain (unguarded) patterns, loaded from `crates/rules/data/contextual_es.tsv`.
pub(super) static ES_PATTERNS: LazyLock<Vec<ContextualPattern>> =
    LazyLock::new(|| parse_patterns(ES_CONTEXTUAL_SRC));

const ES_HABER_AUX_BLOCKERS: &[&str] = &["he", "ha", "has", "han", "hemos", "había", "haya"];

const ES_TUBO_DETERMINERS: &[&str] = &[
    "el", "un", "este", "ese", "aquel", "del", "al", "con", "sin", "otro", "cada", "ningún",
];

pub(super) const ES_GUARDED_PATTERNS: &[GuardedPattern] = &[
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "te hecho una mano",
            target_sub: "hecho",
            replacement: "echo",
            title: "Confusión echo / hecho",
            explanation: "La expresión `echar una mano` usa `echo` (sin `h`).",
        },
        blocked_if_preceded_by: ES_HABER_AUX_BLOCKERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "lo hecho a perder",
            target_sub: "hecho",
            replacement: "echo",
            title: "Confusión echo / hecho",
            explanation: "La expresión `echar a perder` usa `echo` (sin `h`).",
        },
        blocked_if_preceded_by: ES_HABER_AUX_BLOCKERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "tubo que",
            target_sub: "tubo",
            replacement: "tuvo",
            title: "Confusión tuvo / tubo",
            explanation: "Use `tuvo` (pretérito de `tener`) en `tuvo que`.",
        },
        blocked_if_preceded_by: ES_TUBO_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "tubo un",
            target_sub: "tubo",
            replacement: "tuvo",
            title: "Confusión tuvo / tubo",
            explanation: "Use `tuvo` (pretérito de `tener`) en `tuvo un`.",
        },
        blocked_if_preceded_by: ES_TUBO_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "tubo una",
            target_sub: "tubo",
            replacement: "tuvo",
            title: "Confusión tuvo / tubo",
            explanation: "Use `tuvo` (pretérito de `tener`) en `tuvo una`.",
        },
        blocked_if_preceded_by: ES_TUBO_DETERMINERS,
        blocked_if_followed_by: &[],
    },
];
