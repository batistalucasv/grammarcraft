use std::sync::LazyLock;

use super::{ContextualPattern, GuardedPattern, parse_patterns};
use crate::data::PT_BR_CONTEXTUAL_SRC;

/// Plain (unguarded) patterns, loaded from `crates/rules/data/contextual_pt_br.tsv`.
pub(super) static PT_PATTERNS: LazyLock<Vec<ContextualPattern>> =
    LazyLock::new(|| parse_patterns(PT_BR_CONTEXTUAL_SRC));

const PT_AGENTE_DETERMINERS: &[&str] = &[
    "o", "um", "este", "esse", "aquele", "meu", "seu", "nosso", "algum", "nenhum", "cada", "outro",
    "mesmo", "tal", "bom", "mau", "novo", "antigo",
];

const PT_AGENTE_NOUN_MODIFIERS: &[&str] = &[
    "de",
    "do",
    "da",
    "dos",
    "das",
    "químico",
    "química",
    "químicos",
    "biológico",
    "biológica",
    "biológicos",
    "infeccioso",
    "público",
    "pública",
    "federal",
    "imobiliário",
    "imobiliária",
    "secreto",
    "secreta",
    "duplo",
    "social",
    "comunitário",
    "comunitária",
    "penitenciário",
    "penitenciária",
    "financeiro",
    "financeira",
    "policial",
    "autônomo",
    "inteligente",
    "ativo",
    "ativa",
    "externo",
    "externa",
    "causador",
    "patogênico",
];

const PT_MAIS_NEGATION_BLOCKERS: &[&str] = &["não", "nem", "nunca"];

pub(super) const PT_GUARDED_PATTERNS: &[GuardedPattern] = &[
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "tentei mais não",
            target_sub: "mais",
            replacement: "mas",
            title: "Confusão mas/mais",
            explanation: "Use a conjunção adversativa `mas` em `tentei, mas não`.",
        },
        blocked_if_preceded_by: PT_MAIS_NEGATION_BLOCKERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "queria mais não",
            target_sub: "mais",
            replacement: "mas",
            title: "Confusão mas/mais",
            explanation: "Use a conjunção adversativa `mas` antes de `não`.",
        },
        blocked_if_preceded_by: PT_MAIS_NEGATION_BLOCKERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "gostaria mais não",
            target_sub: "mais",
            replacement: "mas",
            title: "Confusão mas/mais",
            explanation: "Use a conjunção adversativa `mas` antes de `não`.",
        },
        blocked_if_preceded_by: PT_MAIS_NEGATION_BLOCKERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "a algum tempo",
            target_sub: "a",
            replacement: "há",
            title: "Confusão a/há",
            explanation: "Use `há` para indicar tempo decorrido (`há algum tempo`).",
        },
        blocked_if_preceded_by: &["daqui"],
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "a pouco tempo",
            target_sub: "a",
            replacement: "há",
            title: "Confusão a/há",
            explanation: "Use `há` para indicar tempo decorrido (`há pouco tempo`).",
        },
        blocked_if_preceded_by: &["daqui"],
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "a tempos",
            target_sub: "a",
            replacement: "há",
            title: "Confusão a/há",
            explanation: "Use `há` para indicar tempo decorrido (`há tempos`).",
        },
        blocked_if_preceded_by: &["tempos", "de", "em"],
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente vai",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente foi",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente está",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente estava",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente tem",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente tinha",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente pode",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente precisa",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente quer",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente sabe",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente faz",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente fez",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente fica",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente conversa",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Com valor de pronome (`nós`), escreve-se separado: `a gente`.",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "agente se vê",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Na expressão `a gente se vê`, escreve-se separado (`a gente`).",
        },
        blocked_if_preceded_by: PT_AGENTE_DETERMINERS,
        blocked_if_followed_by: &[],
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "entre agente",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Em `entre a gente`, escreve-se separado (`a gente`).",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: PT_AGENTE_NOUN_MODIFIERS,
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "com agente",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Em `com a gente`, escreve-se separado (`a gente`).",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: PT_AGENTE_NOUN_MODIFIERS,
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "para agente",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Em `para a gente`, escreve-se separado (`a gente`).",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: PT_AGENTE_NOUN_MODIFIERS,
    },
    GuardedPattern {
        pattern: ContextualPattern {
            needle: "pra agente",
            target_sub: "agente",
            replacement: "a gente",
            title: "Confusão a gente / agente",
            explanation: "Em `pra a gente` / `para a gente`, escreve-se separado (`a gente`).",
        },
        blocked_if_preceded_by: &[],
        blocked_if_followed_by: PT_AGENTE_NOUN_MODIFIERS,
    },
];
