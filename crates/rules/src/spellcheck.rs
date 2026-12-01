use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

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

/// Curated clean-room PT-BR core words for O(1) SymSpell transposition lookup.
const PT_SYMSPELL_WORDS: &[&str] = &[
    "estamos",
    "fazendo",
    "preciso",
    "precisamos",
    "podemos",
    "quero",
    "queremos",
    "temos",
    "concordo",
    "discordo",
    "enviar",
    "receber",
    "revisar",
    "atualizar",
    "melhorar",
    "explicar",
    "confirmar",
    "agendar",
    "reunião",
    "documento",
    "projeto",
    "prazo",
    "resultado",
    "objetivo",
    "método",
    "análise",
    "sistema",
    "modelo",
    "processo",
    "qualidade",
    "versão",
    "exemplo",
    "resumo",
    "conclusão",
    "problema",
    "solução",
    "detalhe",
    "equipe",
    "cliente",
    "usuário",
    "mensagem",
    "idioma",
    "correto",
    "simples",
    "rápido",
    "seguro",
    "importante",
    "possível",
    "necessário",
    "obrigado",
    "trabalho",
    "empresa",
    "pesquisa",
    "relatório",
    "contexto",
    "clareza",
    "escrita",
    "sugestão",
    "correção",
    "mudança",
    "sempre",
    "nunca",
    "porque",
    "quando",
    "agora",
    "depois",
    "antes",
    "mesmo",
    "muito",
    "pouco",
    "sobre",
    "entre",
    "ainda",
    "também",
    "então",
    "talvez",
];

/// Curated clean-room EN core words for O(1) SymSpell transposition lookup.
const EN_SYMSPELL_WORDS: &[&str] = &[
    "about",
    "actually",
    "address",
    "always",
    "analysis",
    "another",
    "answer",
    "because",
    "before",
    "between",
    "business",
    "change",
    "clarity",
    "client",
    "conclusion",
    "confirm",
    "correct",
    "create",
    "deadline",
    "decision",
    "detail",
    "different",
    "document",
    "during",
    "engine",
    "enough",
    "example",
    "explain",
    "first",
    "friend",
    "general",
    "grammar",
    "important",
    "improve",
    "include",
    "information",
    "instead",
    "issue",
    "language",
    "local",
    "meeting",
    "message",
    "method",
    "model",
    "necessary",
    "office",
    "other",
    "people",
    "please",
    "possible",
    "present",
    "problem",
    "process",
    "project",
    "quality",
    "question",
    "really",
    "receive",
    "recommend",
    "report",
    "result",
    "review",
    "schedule",
    "second",
    "section",
    "sentence",
    "should",
    "simple",
    "solution",
    "something",
    "spelling",
    "style",
    "suggestion",
    "summary",
    "system",
    "thanks",
    "their",
    "there",
    "these",
    "thing",
    "think",
    "those",
    "though",
    "through",
    "today",
    "together",
    "tomorrow",
    "update",
    "version",
    "without",
    "writing",
    "written",
];

/// Symmetric Delete (SymSpell) index (Wolf Garbe, MIT algorithm) supporting
/// O(1) single-character-deletion bucket lookup for adjacent transpositions.
struct SymSpellIndex {
    words: HashSet<&'static str>,
    deletes: HashMap<String, Vec<&'static str>>,
}

impl SymSpellIndex {
    fn build(lexicon: &[&'static str]) -> Self {
        let mut words = HashSet::with_capacity(lexicon.len());
        let mut deletes: HashMap<String, Vec<&'static str>> = HashMap::new();
        for &word in lexicon {
            words.insert(word);
            let chars: Vec<char> = word.chars().collect();
            for skip in 0..chars.len() {
                let mut key = String::with_capacity(word.len());
                for (i, &ch) in chars.iter().enumerate() {
                    if i != skip {
                        key.push(ch);
                    }
                }
                let entry = deletes.entry(key).or_default();
                if !entry.contains(&word) {
                    entry.push(word);
                }
            }
        }
        Self { words, deletes }
    }

    fn suggest_transposition(&self, lower: &str) -> Option<&'static str> {
        if self.words.contains(lower) {
            return None;
        }
        let query_chars: Vec<char> = lower.chars().collect();
        if query_chars.len() < 5 || query_chars.len() > 40 {
            return None;
        }
        let mut best: Option<&'static str> = None;
        for skip in 0..query_chars.len() {
            let mut key = String::with_capacity(lower.len());
            for (i, &ch) in query_chars.iter().enumerate() {
                if i != skip {
                    key.push(ch);
                }
            }
            let Some(candidates) = self.deletes.get(&key) else {
                continue;
            };
            for &cand in candidates {
                if is_single_adjacent_transposition(&query_chars, cand) {
                    if let Some(prev) = best {
                        if prev != cand {
                            return None;
                        }
                    } else {
                        best = Some(cand);
                    }
                }
            }
        }
        best
    }
}

fn is_single_adjacent_transposition(query: &[char], candidate: &str) -> bool {
    let cand_chars: Vec<char> = candidate.chars().collect();
    if query.len() != cand_chars.len() {
        return false;
    }
    let mut diffs = [0usize; 3];
    let mut diff_count = 0usize;
    for i in 0..query.len() {
        if query[i] != cand_chars[i] {
            if diff_count >= 2 {
                return false;
            }
            diffs[diff_count] = i;
            diff_count += 1;
        }
    }
    diff_count == 2
        && diffs[1] == diffs[0] + 1
        && query[diffs[0]] == cand_chars[diffs[1]]
        && query[diffs[1]] == cand_chars[diffs[0]]
}

static PT_SYMSPELL: LazyLock<SymSpellIndex> =
    LazyLock::new(|| SymSpellIndex::build(PT_SYMSPELL_WORDS));
static EN_SYMSPELL: LazyLock<SymSpellIndex> =
    LazyLock::new(|| SymSpellIndex::build(EN_SYMSPELL_WORDS));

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
            let direct = table
                .iter()
                .find(|(typo, _)| *typo == lower)
                .map(|(_, f)| *f);
            let symspell = if direct.is_none() {
                let is_mid_sentence_proper =
                    start > 0 && word.chars().next().is_some_and(char::is_uppercase);
                if is_mid_sentence_proper {
                    None
                } else if is_pt {
                    PT_SYMSPELL.suggest_transposition(&lower)
                } else if is_en {
                    EN_SYMSPELL.suggest_transposition(&lower)
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(fixed) = direct.or(symspell) {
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
