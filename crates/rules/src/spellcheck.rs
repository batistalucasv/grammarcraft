use craft_proof::ProofLang;
use grammarcraft_core::{Confidence, IssueCategory, Replacement, Severity};

use crate::RawFinding;
use crate::clarity::{is_portuguese, is_spanish};

const PT_TYPOS: &[(&str, &str)] = &[
    ("oque", "o que"),
    ("concerteza", "com certeza"),
    ("derrepente", "de repente"),
    ("porisso", "por isso"),
    ("apartir", "a partir"),
    ("emfim", "enfim"),
    ("tbm", "também"),
    ("tb", "também"),
    ("vc", "você"),
    ("vcs", "vocês"),
    ("pq", "por que"),
    ("obg", "obrigado"),
    ("msm", "mesmo"),
    ("qnd", "quando"),
    ("hj", "hoje"),
    ("nao", "não"),
    ("entao", "então"),
    ("voce", "você"),
    ("tambem", "também"),
    ("estavamos", "estávamos"),
    ("estao", "estão"),
    ("sao", "são"),
    ("fazeno", "fazendo"),
    ("fasendo", "fazendo"),
    ("excessão", "exceção"),
    ("exceçao", "exceção"),
    ("advinhar", "adivinhar"),
    ("beneficiente", "beneficente"),
    ("mendingo", "mendigo"),
    ("asterístico", "asterisco"),
    ("mortandela", "mortadela"),
    ("pobrema", "problema"),
    ("previlegio", "privilégio"),
    ("consiencia", "consciência"),
    ("consciencia", "consciência"),
    ("necessario", "necessário"),
    ("necesario", "necessário"),
    ("possivel", "possível"),
    ("impossivel", "impossível"),
    ("dificil", "difícil"),
    ("facil", "fácil"),
    ("rapido", "rápido"),
    ("unico", "único"),
    ("publico", "público"),
    ("informacao", "informação"),
    ("informacoes", "informações"),
    ("atencao", "atenção"),
    ("solucao", "solução"),
    ("decisao", "decisão"),
    ("reuniao", "reunião"),
    ("versao", "versão"),
    ("situacao", "situação"),
    ("condicao", "condição"),
    ("comunicacao", "comunicação"),
    ("educacao", "educação"),
    ("organizacao", "organização"),
    ("verificacao", "verificação"),
    ("explicacao", "explicação"),
    ("aplicacao", "aplicação"),
    ("revisao", "revisão"),
    ("conclusao", "conclusão"),
    ("avaliacao", "avaliação"),
    ("recomendacao", "recomendação"),
    ("correcao", "correção"),
    ("traducao", "tradução"),
    ("redacao", "redação"),
    ("funcao", "função"),
    ("relacao", "relação"),
    ("questao", "questão"),
    ("padrao", "padrão"),
];

const EN_TYPOS: &[(&str, &str)] = &[
    ("vry", "very"),
    ("teh", "the"),
    ("hte", "the"),
    ("recieve", "receive"),
    ("recieved", "received"),
    ("seperate", "separate"),
    ("definately", "definitely"),
    ("definatly", "definitely"),
    ("occured", "occurred"),
    ("occurence", "occurrence"),
    ("untill", "until"),
    ("wich", "which"),
    ("whith", "with"),
    ("wiht", "with"),
    ("becuase", "because"),
    ("becasue", "because"),
    ("beacuse", "because"),
    ("thier", "their"),
    ("freind", "friend"),
    ("acheive", "achieve"),
    ("beleive", "believe"),
    ("adress", "address"),
    ("accomodate", "accommodate"),
    ("begining", "beginning"),
    ("buisness", "business"),
    ("calender", "calendar"),
    ("comming", "coming"),
    ("enviroment", "environment"),
    ("goverment", "government"),
    ("independant", "independent"),
    ("knowlege", "knowledge"),
    ("langauge", "language"),
    ("maintainance", "maintenance"),
    ("managment", "management"),
    ("neccessary", "necessary"),
    ("necesary", "necessary"),
    ("priviledge", "privilege"),
    ("publically", "publicly"),
    ("refered", "referred"),
    ("relavant", "relevant"),
    ("remeber", "remember"),
    ("succesful", "successful"),
    ("sucess", "success"),
    ("tommorow", "tomorrow"),
    ("tomorow", "tomorrow"),
    ("truely", "truly"),
    ("writting", "writing"),
    ("writen", "written"),
    ("grammer", "grammar"),
    ("speling", "spelling"),
    ("eror", "error"),
    ("mesage", "message"),
    ("documnet", "document"),
    ("projcet", "project"),
    ("somthing", "something"),
    ("evry", "every"),
    ("todya", "today"),
    ("yestarday", "yesterday"),
    ("importnt", "important"),
    ("diffrent", "different"),
    ("probaly", "probably"),
    ("realy", "really"),
    ("alway", "always"),
    ("alot", "a lot"),
    ("dont", "don't"),
    ("didnt", "didn't"),
    ("doesnt", "doesn't"),
    ("isnt", "isn't"),
    ("wasnt", "wasn't"),
    ("werent", "weren't"),
    ("wont", "won't"),
    ("wouldnt", "wouldn't"),
    ("couldnt", "couldn't"),
    ("shouldnt", "shouldn't"),
];

const ES_TYPOS: &[(&str, &str)] = &[
    ("acer", "hacer"),
    ("avia", "había"),
    ("tambien", "también"),
    ("despues", "después"),
    ("ademas", "además"),
    ("atencion", "atención"),
    ("informacion", "información"),
    ("solucion", "solución"),
    ("conclusion", "conclusión"),
    ("evaluacion", "evaluación"),
    ("recomendacion", "recomendación"),
    ("explicacion", "explicación"),
    ("comunicacion", "comunicación"),
    ("educacion", "educación"),
    ("organizacion", "organización"),
    ("version", "versión"),
    ("reunion", "reunión"),
    ("correccion", "corrección"),
    ("traduccion", "traducción"),
    ("redaccion", "redacción"),
    ("funcion", "función"),
    ("accion", "acción"),
    ("relacion", "relación"),
    ("cuestion", "cuestión"),
    ("dificil", "difícil"),
    ("facil", "fácil"),
    ("rapido", "rápido"),
    ("unico", "único"),
    ("publico", "público"),
    ("tmb", "también"),
    ("xq", "por qué"),
];

const EN_GRAMMAR_PHRASES: &[(&str, &str, &str)] = &[
    (
        "was write",
        "was written",
        "Use past participle `written` after `was`.",
    ),
    (
        "were write",
        "were written",
        "Use past participle `written` after `were`.",
    ),
    (
        "is write",
        "is written",
        "Use past participle `written` after `is`.",
    ),
    (
        "are write",
        "are written",
        "Use past participle `written` after `are`.",
    ),
];

pub(crate) fn check_paragraph(para_text: &str, lang: ProofLang) -> Vec<RawFinding> {
    let mut out = Vec::new();
    let is_pt = is_portuguese(lang);
    let is_es = is_spanish(lang);
    let is_en = lang.is_english();
    let (table, title, explanation_prefix) = if is_pt {
        (
            PT_TYPOS,
            "Ortografia",
            "Possível erro de digitação; considere",
        )
    } else if is_es {
        (
            ES_TYPOS,
            "Ortografía",
            "Posible error tipográfico; considere",
        )
    } else if is_en {
        (EN_TYPOS, "Spelling", "Possible typo; consider")
    } else {
        return out;
    };

    let mut idx = 0usize;
    let bytes = para_text.as_bytes();
    while idx < bytes.len() {
        let Some(ch) = para_text.get(idx..).and_then(|s| s.chars().next()) else {
            break;
        };
        if !ch.is_alphabetic() {
            idx = idx.saturating_add(ch.len_utf8());
            continue;
        }
        let start = idx;
        let mut end = start.saturating_add(ch.len_utf8());
        while let Some(next) = para_text.get(end..).and_then(|s| s.chars().next()) {
            if next.is_alphabetic() {
                end = end.saturating_add(next.len_utf8());
            } else {
                break;
            }
        }
        let prev_char = para_text.get(..start).and_then(|s| s.chars().next_back());
        let next_char = para_text.get(end..).and_then(|s| s.chars().next());
        let isolated = !matches!(prev_char, Some('\'' | '’' | '-' | '_'))
            && !matches!(next_char, Some('\'' | '’' | '-' | '_'));
        if isolated && let Some(word) = para_text.get(start..end) {
            let lower = word.to_lowercase();
            if let Some((_, fixed)) = table.iter().find(|(typo, _)| *typo == lower) {
                let cased = match_case(word, fixed);
                if cased != word {
                    out.push(RawFinding {
                        rule_id: "proof.spelling",
                        category: IssueCategory::SpellingAndGrammar,
                        severity: Severity::Warning,
                        confidence: Confidence::High,
                        rel_start: start,
                        rel_end: end,
                        title: title.to_owned(),
                        explanation: format!("{explanation_prefix} `{cased}`."),
                        replacements: vec![Replacement::new(cased)],
                    });
                }
            }
        }
        idx = end;
    }

    if is_en {
        check_en_grammar_phrases(para_text, &mut out);
    }

    out
}

fn check_en_grammar_phrases(para_text: &str, out: &mut Vec<RawFinding>) {
    let lower = para_text.to_lowercase();
    if lower.len() != para_text.len() {
        return;
    }
    for &(needle, replacement, explanation) in EN_GRAMMAR_PHRASES {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            let left_ok = lower
                .get(..start)
                .and_then(|s| s.chars().next_back())
                .is_none_or(|c| !c.is_alphanumeric());
            let right_ok = lower
                .get(end..)
                .and_then(|s| s.chars().next())
                .is_none_or(|c| !c.is_alphanumeric());
            if left_ok
                && right_ok
                && let Some(orig) = para_text.get(start..end)
            {
                let cased = match_case(orig, replacement);
                out.push(RawFinding {
                    rule_id: "grammar.en_participle",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: start,
                    rel_end: end,
                    title: "Grammar".to_owned(),
                    explanation: explanation.to_owned(),
                    replacements: vec![Replacement::new(cased)],
                });
            }
            cursor = end;
        }
    }
}

fn match_case(orig: &str, replacement: &str) -> String {
    let is_all_upper = orig.chars().any(char::is_alphabetic)
        && orig
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(char::is_uppercase);
    if is_all_upper {
        return replacement.to_uppercase();
    }
    let first_upper = orig.chars().next().is_some_and(char::is_uppercase);
    if !first_upper {
        return replacement.to_owned();
    }
    let mut chars = replacement.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = first.to_uppercase().to_string();
    out.push_str(chars.as_str());
    out
}
