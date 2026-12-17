use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use craft_proof::ProofLang;
use grammarcraft_core::{Confidence, IssueCategory, Replacement, Severity};

use crate::RawFinding;
use crate::case_fold::CaseFolded;
use crate::clarity::{is_portuguese, is_spanish};

#[path = "pt_br_lexicon.rs"]
mod pt_br_lexicon;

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

fn fold_pt_char(ch: char) -> char {
    match ch {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

fn fold_pt_str(s: &str) -> String {
    s.chars().map(fold_pt_char).collect()
}

fn is_pt_vowel(ch: char) -> bool {
    matches!(ch, 'a' | 'e' | 'i' | 'o' | 'u')
}

fn is_pt_consonant(ch: char) -> bool {
    ch.is_ascii_alphabetic() && !is_pt_vowel(ch)
}

fn is_valid_pt_3cons_cluster(c0: char, c1: char, c2: char) -> bool {
    if (c0 == 'n' && matches!(c1, 'p' | 'b')) || (c0 == 'm' && !matches!(c1, 'p' | 'b' | 'n')) {
        return false;
    }
    // Valid onset digraph (c1, c2) preceded by a valid coda consonant c0.
    let valid_onset_r = matches!(c1, 'p' | 'b' | 't' | 'd' | 'c' | 'g' | 'f' | 'v') && c2 == 'r';
    let valid_onset_l = matches!(c1, 'p' | 'b' | 'c' | 'g' | 'f') && c2 == 'l';
    let valid_onset_h = matches!(c1, 'c' | 'l' | 'n') && c2 == 'h';
    if valid_onset_r || valid_onset_l || valid_onset_h {
        if c0 == 'b' && c1 == 'l' && c2 == 'h' {
            return false;
        }
        if matches!(c0, 'n' | 'm' | 'r' | 'l' | 's' | 'x' | 'b' | 'd') {
            return true;
        }
    }
    // Valid coda digraph (c0, c1) such as ns/rs/bs/ps/ds before a single consonant onset.
    matches!(
        (c0, c1),
        ('n', 's') | ('r', 's') | ('b', 's') | ('p', 's') | ('d', 's')
    ) && !matches!(c2, 'h' | 'j' | 'k' | 'w' | 'y' | 'z')
}

/// Returns `true` when the folded PT-BR token contains an orthographically
/// impossible Portuguese letter/cluster touching `pos`.
fn has_improbable_pt_cluster_at(chars: &[char], pos: usize) -> bool {
    let Some(&ch) = chars.get(pos) else {
        return false;
    };
    if matches!(ch, 'k' | 'w' | 'y') {
        return true;
    }
    let prev = pos.checked_sub(1).and_then(|i| chars.get(i)).copied();
    let next = chars.get(pos + 1).copied();

    // Triple identical characters are never valid in Portuguese.
    if prev == Some(ch) && next == Some(ch) {
        return true;
    }
    if let Some(p2) = pos.checked_sub(2).and_then(|i| chars.get(i)).copied()
        && p2 == ch
        && prev == Some(ch)
    {
        return true;
    }
    if let Some(n2) = chars.get(pos + 2).copied()
        && next == Some(ch)
        && n2 == ch
    {
        return true;
    }

    // Invalid doubled letters (Portuguese only doubles r, s, e, o, c, n in native/learned words).
    if (prev == Some(ch) || next == Some(ch)) && !matches!(ch, 'r' | 's' | 'e' | 'o' | 'c' | 'n') {
        return true;
    }

    // Nasal before p/b must be `m`, and `m` before other consonants (except p/b/n) is invalid.
    if ch == 'n' && matches!(next, Some('p' | 'b')) {
        return true;
    }
    if prev == Some('n') && matches!(ch, 'p' | 'b') {
        return true;
    }
    if ch == 'm' && next.is_some_and(|n| is_pt_consonant(n) && !matches!(n, 'p' | 'b' | 'n')) {
        return true;
    }
    if prev == Some('m') && is_pt_consonant(ch) && !matches!(ch, 'p' | 'b' | 'n') {
        return true;
    }

    // `q` must always be followed by `u`; `j` is never followed by a consonant.
    if ch == 'q' && next != Some('u') {
        return true;
    }
    if prev == Some('q') && ch != 'u' {
        return true;
    }
    if ch == 'j' && next.is_some_and(is_pt_consonant) {
        return true;
    }
    if prev == Some('j') && is_pt_consonant(ch) {
        return true;
    }
    // `h` after a consonant only occurs in `ch`, `lh`, `nh`.
    if ch == 'h' && prev.is_some_and(|p| is_pt_consonant(p) && !matches!(p, 'c' | 'l' | 'n')) {
        return true;
    }
    if next == Some('h') && is_pt_consonant(ch) && !matches!(ch, 'c' | 'l' | 'n') {
        return true;
    }
    // `v` before a consonant only occurs in `vr` (`livro`, `palavra`).
    if ch == 'v' && next.is_some_and(|n| is_pt_consonant(n) && n != 'r') {
        return true;
    }
    if prev == Some('v') && is_pt_consonant(ch) && ch != 'r' {
        return true;
    }

    // Check any 3-consonant window overlapping `pos`.
    let win_start = pos.saturating_sub(2);
    let win_end = pos.min(chars.len().saturating_sub(3));
    if chars.len() >= 3 {
        for i in win_start..=win_end {
            let (Some(&c0), Some(&c1), Some(&c2)) =
                (chars.get(i), chars.get(i + 1), chars.get(i + 2))
            else {
                continue;
            };
            if is_pt_consonant(c0)
                && is_pt_consonant(c1)
                && is_pt_consonant(c2)
                && !is_valid_pt_3cons_cluster(c0, c1, c2)
            {
                return true;
            }
        }
    }
    false
}

fn has_any_improbable_pt_cluster(chars: &[char]) -> bool {
    (0..chars.len()).any(|i| has_improbable_pt_cluster_at(chars, i))
}

/// Guard against flagging valid morphologically inflected/derived Portuguese words
/// that are absent from the compact lexicon.
fn looks_like_pt_inflection(lower: &str, folded: &str) -> bool {
    const PT_INFLECTION_SUFFIXES: &[&str] = &[
        "mente", "ções", "ção", "sões", "são", "dades", "dade", "ismos", "ismo", "istas", "ista",
        "áveis", "ável", "íveis", "ível", "ando", "endo", "indo", "ados", "adas", "ado", "ada",
        "idos", "idas", "ido", "ida", "amos", "emos", "imos", "aram", "eram", "iram", "ariam",
        "eriam", "iriam", "aria", "eria", "iria", "arei", "erei", "irei", "arão", "erão", "irão",
        "ará", "erá", "irá", "ávamos", "íamos", "avam", "ava", "ara", "era", "ira", "inhas",
        "inhos", "inha", "inho", "ões", "ães", "eis", "ais", "mentos", "mento", "agens", "agem",
        "ários", "árias", "ário", "ária", "órios", "órias", "ório", "ória", "eiros", "eiras",
        "eiro", "eira", "dores", "doras", "tores", "toras",
    ];
    let char_len = lower.chars().count();
    for &suffix in PT_INFLECTION_SUFFIXES {
        let suf_chars = suffix.chars().count();
        if char_len >= suf_chars + 3 && lower.ends_with(suffix) {
            return true;
        }
    }
    // Also guard folded endings for unaccented stems like `-coes`, `-avel`, `-ivel`.
    const FOLDED_SUFFIXES: &[&str] = &[
        "mente", "dade", "dades", "ismo", "ista", "ando", "endo", "indo",
    ];
    let folded_len = folded.len();
    for &suffix in FOLDED_SUFFIXES {
        if folded_len >= suffix.len() + 3 && folded.ends_with(suffix) {
            return true;
        }
    }
    false
}

fn delete_char_at(chars: &[char], skip: usize) -> String {
    let mut key = String::with_capacity(chars.len());
    for (i, &ch) in chars.iter().enumerate() {
        if i != skip {
            key.push(ch);
        }
    }
    key
}

fn is_folded_adjacent_transposition(query_folded: &[char], candidate: &str) -> bool {
    let cand_folded: Vec<char> = candidate.chars().map(fold_pt_char).collect();
    if query_folded.len() != cand_folded.len() {
        return false;
    }
    let mut diffs = [0usize; 3];
    let mut diff_count = 0usize;
    for i in 0..query_folded.len() {
        if query_folded[i] != cand_folded[i] {
            if diff_count >= 2 {
                return false;
            }
            diffs[diff_count] = i;
            diff_count += 1;
        }
    }
    diff_count == 2
        && diffs[1] == diffs[0] + 1
        && query_folded[diffs[0]] == cand_folded[diffs[1]]
        && query_folded[diffs[1]] == cand_folded[diffs[0]]
}

fn interior_missing_char_pos(query_folded: &[char], candidate: &str) -> Option<usize> {
    let cand_folded: Vec<char> = candidate.chars().map(fold_pt_char).collect();
    if cand_folded.len() != query_folded.len() + 1 {
        return None;
    }
    let mut pos = query_folded.len();
    for i in 0..query_folded.len() {
        if query_folded[i] != cand_folded[i] {
            pos = i;
            break;
        }
    }
    if pos == 0 || pos + 1 >= cand_folded.len() {
        return None;
    }
    if cand_folded.get(pos + 1..) == query_folded.get(pos..) {
        Some(pos)
    } else {
        None
    }
}

fn is_single_folded_substitution_at(query_folded: &[char], candidate: &str, pos: usize) -> bool {
    let cand_folded: Vec<char> = candidate.chars().map(fold_pt_char).collect();
    if query_folded.len() != cand_folded.len() || pos == 0 || pos + 1 >= query_folded.len() {
        return false;
    }
    if query_folded.get(pos) == cand_folded.get(pos) {
        return false;
    }
    query_folded.get(..pos) == cand_folded.get(..pos)
        && query_folded.get(pos + 1..) == cand_folded.get(pos + 1..)
}

/// Clean-room PT-BR SymSpell index backed by the two-tier lexicon in `pt_br_lexicon`.
///
/// Uses accent-folded Symmetric Delete buckets for O(1) lookup with strict
/// morphological and phonotactic guards so valid Portuguese prose has zero
/// false positives while real typos are caught in sub-millisecond time.
struct PtSymSpellIndex {
    words: HashSet<&'static str>,
    folded_words: HashSet<String>,
    folded_suggest_map: HashMap<String, Vec<&'static str>>,
    folded_deletes: HashMap<String, Vec<&'static str>>,
}

impl PtSymSpellIndex {
    fn build(suggest_words: &[&'static str], known_forms: &[&'static str]) -> Self {
        let total = suggest_words.len() + known_forms.len();
        let mut words = HashSet::with_capacity(total);
        let mut folded_words = HashSet::with_capacity(total);
        let mut folded_suggest_map: HashMap<String, Vec<&'static str>> =
            HashMap::with_capacity(suggest_words.len());
        let mut folded_deletes: HashMap<String, Vec<&'static str>> =
            HashMap::with_capacity(suggest_words.len() * 8);

        for &word in suggest_words {
            words.insert(word);
            let folded_chars: Vec<char> = word.chars().map(fold_pt_char).collect();
            let folded: String = folded_chars.iter().collect();
            folded_words.insert(folded.clone());

            let suggest_entry = folded_suggest_map.entry(folded).or_default();
            if !suggest_entry.contains(&word) {
                suggest_entry.push(word);
            }

            for skip in 0..folded_chars.len() {
                let key = delete_char_at(&folded_chars, skip);
                let entry = folded_deletes.entry(key).or_default();
                if !entry.contains(&word) {
                    entry.push(word);
                }
            }
        }

        for &word in known_forms {
            words.insert(word);
            folded_words.insert(fold_pt_str(word));
        }

        Self {
            words,
            folded_words,
            folded_suggest_map,
            folded_deletes,
        }
    }

    fn suggest(&self, lower: &str) -> Option<&'static str> {
        if self.words.contains(lower) {
            return None;
        }
        let folded_chars: Vec<char> = lower.chars().map(fold_pt_char).collect();
        let len = folded_chars.len();
        if !(5..=40).contains(&len) {
            return None;
        }
        let folded: String = folded_chars.iter().collect();
        // Skip accent-only variants (handled explicitly by PT_TYPOS & pt_br_everyday
        // without risking false positives on Portuguese accent homographs).
        if self.folded_words.contains(folded.as_str()) {
            return None;
        }

        // Priority 1: Adjacent transposition (accent-folded, e.g. `proejto -> projeto`,
        // `relatroio -> relatório`, `docuemnto -> documento`).
        if let Some(transp) = self.suggest_transposition(&folded_chars) {
            return Some(transp);
        }

        // Morphological inflection guard before non-transposition distance-1 edits.
        if looks_like_pt_inflection(lower, &folded) && !has_any_improbable_pt_cluster(&folded_chars)
        {
            return None;
        }

        // Priority 2: Single interior missing character (e.g. `trablho -> trabalho`,
        // `obrigdo -> obrigado`).
        if len >= 6
            && let Some(missing) = self.suggest_missing_char(&folded_chars, &folded)
        {
            return Some(missing);
        }

        // Priority 3: Single extra character (doubled letter or interior cluster).
        if len >= 6
            && let Some(extra) = self.suggest_extra_char(&folded_chars)
        {
            return Some(extra);
        }

        // Priority 4: Single interior substitution creating an improbable PT cluster.
        if len >= 7 {
            return self.suggest_substitution(&folded_chars);
        }

        None
    }

    fn suggest_transposition(&self, folded_chars: &[char]) -> Option<&'static str> {
        let mut best: Option<&'static str> = None;
        for skip in 0..folded_chars.len() {
            let key = delete_char_at(folded_chars, skip);
            let Some(candidates) = self.folded_deletes.get(&key) else {
                continue;
            };
            for &cand in candidates {
                if is_folded_adjacent_transposition(folded_chars, cand) {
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

    fn suggest_missing_char(&self, folded_chars: &[char], folded: &str) -> Option<&'static str> {
        let candidates = self.folded_deletes.get(folded)?;
        let mut best: Option<&'static str> = None;
        for &cand in candidates {
            if interior_missing_char_pos(folded_chars, cand).is_some() {
                if let Some(prev) = best {
                    if prev != cand {
                        return None;
                    }
                } else {
                    best = Some(cand);
                }
            }
        }
        best
    }

    fn suggest_extra_char(&self, folded_chars: &[char]) -> Option<&'static str> {
        let len = folded_chars.len();
        let mut best: Option<&'static str> = None;
        for skip in 1..len {
            let Some(&ch) = folded_chars.get(skip) else {
                continue;
            };
            let is_doubled =
                folded_chars.get(skip - 1) == Some(&ch) || folded_chars.get(skip + 1) == Some(&ch);
            let allowed = if is_doubled {
                !matches!(ch, 'r' | 's' | 'e' | 'o')
                    || (matches!(ch, 'e' | 'o') && len >= 8)
                    || has_improbable_pt_cluster_at(folded_chars, skip)
            } else {
                len >= 7 && skip + 1 < len && has_improbable_pt_cluster_at(folded_chars, skip)
            };
            if !allowed {
                continue;
            }
            let key = delete_char_at(folded_chars, skip);
            let Some(candidates) = self.folded_suggest_map.get(&key) else {
                continue;
            };
            for &cand in candidates {
                if let Some(prev) = best {
                    if prev != cand {
                        return None;
                    }
                } else {
                    best = Some(cand);
                }
            }
        }
        best
    }

    fn suggest_substitution(&self, folded_chars: &[char]) -> Option<&'static str> {
        let len = folded_chars.len();
        let mut best: Option<&'static str> = None;
        for pos in 1..len.saturating_sub(1) {
            if !has_improbable_pt_cluster_at(folded_chars, pos) {
                continue;
            }
            let key = delete_char_at(folded_chars, pos);
            let Some(candidates) = self.folded_deletes.get(&key) else {
                continue;
            };
            for &cand in candidates {
                if is_single_folded_substitution_at(folded_chars, cand, pos) {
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

static PT_SYMSPELL: LazyLock<PtSymSpellIndex> = LazyLock::new(|| {
    PtSymSpellIndex::build(
        pt_br_lexicon::PT_BR_SUGGEST_WORDS,
        pt_br_lexicon::PT_BR_KNOWN_FORMS,
    )
});
static EN_SYMSPELL: LazyLock<SymSpellIndex> =
    LazyLock::new(|| SymSpellIndex::build(EN_SYMSPELL_WORDS));

fn is_sentence_start(text: &str, start: usize) -> bool {
    let prefix = text.get(..start).unwrap_or("").trim_end();
    prefix.is_empty()
        || prefix
            .chars()
            .next_back()
            .is_some_and(|c| matches!(c, '.' | '!' | '?' | '\n' | '\r' | '…'))
}

fn is_all_caps_word(word: &str) -> bool {
    let mut alpha_count = 0usize;
    for ch in word.chars() {
        if ch.is_alphabetic() {
            if !ch.is_uppercase() {
                return false;
            }
            alpha_count += 1;
        }
    }
    alpha_count >= 2
}

fn has_internal_uppercase(word: &str) -> bool {
    word.chars().skip(1).any(char::is_uppercase)
}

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
    let mut in_backticks = false;
    let bytes = para_text.as_bytes();
    while idx < bytes.len() {
        let Some(ch) = para_text.get(idx..).and_then(|s| s.chars().next()) else {
            break;
        };
        if ch == '`' {
            if in_backticks {
                in_backticks = false;
            } else if para_text
                .get(idx + 1..)
                .is_some_and(|rest| rest.contains('`'))
            {
                in_backticks = true;
            }
            idx = idx.saturating_add(1);
            continue;
        }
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
        let next_after_dot = next_char == Some('.')
            && para_text
                .get(end + 1..)
                .and_then(|s| s.chars().next())
                .is_some_and(char::is_alphanumeric);
        let url_scheme =
            next_char == Some(':') && para_text.get(end..).is_some_and(|s| s.starts_with("://"));
        let isolated = !in_backticks
            && !matches!(
                prev_char,
                Some('\'' | '’' | '-' | '_' | '/' | '\\' | '@' | '.' | ':' | '`')
            )
            && !matches!(
                next_char,
                Some('\'' | '’' | '-' | '_' | '/' | '\\' | '@' | '`')
            )
            && !prev_char.is_some_and(char::is_numeric)
            && !next_char.is_some_and(char::is_numeric)
            && !next_after_dot
            && !url_scheme;
        if isolated && let Some(word) = para_text.get(start..end) {
            let lower = word.to_lowercase();
            let direct = table
                .iter()
                .find(|(typo, _)| *typo == lower)
                .map(|(_, f)| *f);
            let symspell = if direct.is_none() {
                let is_mid_sentence_proper = !is_sentence_start(para_text, start)
                    && word.chars().next().is_some_and(char::is_uppercase);
                let skip_symspell = is_mid_sentence_proper
                    || is_all_caps_word(word)
                    || has_internal_uppercase(word);
                if skip_symspell {
                    None
                } else if is_pt {
                    PT_SYMSPELL.suggest(&lower)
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
    let folded = CaseFolded::new(para_text);
    let lower = folded.as_str();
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
                && let Some((orig_start, orig_end, orig)) = folded.map_slice(para_text, start, end)
            {
                let cased = match_case(orig, replacement);
                out.push(RawFinding {
                    rule_id: "grammar.en_participle",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: orig_start,
                    rel_end: orig_end,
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

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use craft_proof::ProofLang;
    use grammarcraft_core::{
        Document, IgnoredIssueSet, PersonalDictionary, StyleGuide, WritingGoals,
    };

    use super::{PT_SYMSPELL, check_paragraph, pt_br_lexicon};
    use crate::AnalysisEngine;

    fn first_replacement(text: &str, lang: ProofLang) -> Option<String> {
        check_paragraph(text, lang)
            .into_iter()
            .find_map(|f| f.replacements.into_iter().next().map(|r| r.text))
    }

    #[test]
    fn pt_br_symspell_catches_real_typos() {
        let cases = [
            ("Precisamos revisar o proejto hoje.", "projeto"),
            ("O docuemnto foi enviado ontem.", "documento"),
            ("Nosso trablho ficou pronto.", "trabalho"),
            ("Muito obrigdo pela ajuda.", "obrigado"),
            ("A reuniao começa cedo.", "reunião"),
            ("Enviei o relatroio mensal.", "relatório"),
            ("Assinamos o contarto novo.", "contrato"),
            ("Resolvemos o probelma ontem.", "problema"),
            ("Vou escrveer o texto agora.", "escrever"),
            ("Recebi sua mensgaem cedo.", "mensagem"),
            // Extra character (doubled & improbable cluster)
            ("Ajustamos o projjeto final.", "projeto"),
            ("O documeento está salvo.", "documento"),
            ("Terminamos o trabalhho hoje.", "trabalho"),
            // Single interior substitution with improbable PT cluster
            ("Atualizamos o projrto inteiro.", "projeto"),
            ("Revisamos o documrnto ontem.", "documento"),
            ("Aquele trabalko exige calma.", "trabalho"),
            ("Isso é muito inportante aqui.", "importante"),
        ];

        for lang in [
            ProofLang::from_tag(Some("pt-BR")),
            ProofLang::from_tag(Some("pt")),
            ProofLang::from_tag(Some("pt-PT")),
        ] {
            for (text, expected) in cases {
                let got = first_replacement(text, lang);
                assert_eq!(
                    got.as_deref(),
                    Some(expected),
                    "lang={lang:?} text={text:?}"
                );
            }
        }
    }

    #[test]
    fn pt_br_symspell_preserves_capitalization() {
        let pt = ProofLang::from_tag(Some("pt-BR"));
        assert_eq!(
            first_replacement("Proejto novo entregue.", pt).as_deref(),
            Some("Projeto")
        );
        assert_eq!(
            first_replacement("Tudo certo. Proejto entregue.", pt).as_deref(),
            Some("Projeto")
        );
        assert_eq!(
            first_replacement("Docuemnto pronto agora.", pt).as_deref(),
            Some("Documento")
        );
    }

    #[test]
    fn pt_br_symspell_zero_false_positives_on_valid_prose() {
        let pt = ProofLang::from_tag(Some("pt-BR"));
        let paragraphs = [
            // Required everyday, tech, and business vocabulary + inflections
            "Os trabalhos, projetos, documentos e contratos foram revisados sem problemas.",
            "Muito obrigada pelas mensagens, melhorias, sugestões e correções enviadas.",
            "Nas reuniões escrevemos sobre gramática, ortografia, dicionário, parágrafo, sentença, frase, frases, palavra, palavras, texto e textos.",
            "Estamos revisando e analisando o aplicativo, a extensão e o navegador em português brasileiro.",
            "Os computadores dos desenvolvedores entregam alta qualidade, velocidade e funcionalidade.",
            "Nós enviamos tudo, eu enviei ontem, e gostaria de confirmar o que precisamos, podemos, devemos e queremos fazer.",
            "Conseguimos, finalizamos, atualizamos, adicionamos, removemos, verificamos, testamos, implementamos, configuramos e instalamos o sistema.",
            "O serviço está rodando e treinando novos modelos no servidor e nos servidores dos usuários e clientes.",
            "A equipe e as equipes da empresa e das empresas organizaram os sistemas, arquivos, pastas, botões, cartões, telas, janelas, serviços, códigos, erros, avisos e notas.",
            "Cada botão, cartão, tela, janela, pasta, arquivo, código, erro, aviso, nota, modelo e serviço funciona corretamente.",
            // Everyday email & business prose
            "Bom dia! Agradeço pelo retorno rápido sobre o cronograma da semana. Assim que concluirmos a revisão do orçamento, compartilharei a versão atualizada com todos os participantes.",
            "Conforme combinamos na chamada de ontem, priorizamos a estabilidade do banco de dados, a clareza da documentação técnica e a compatibilidade com versões anteriores.",
            // Academic & morphologically rich words (including derived words beyond the compact lexicon)
            "A escalabilidade, a interoperabilidade, a observabilidade e a reprodutibilidade dos experimentos aumentaram significativamente quando padronizamos o pipeline.",
            "Reestruturamos, refatoramos e descompactamos os pacotes antes de validar a conformidade dos artefatos gerados automaticamente.",
            "Quem revisado, analisado, implementado, configurado e instalado estiver, pode prosseguir sem hesitar; quem revisara ou falara antes também concordou.",
            // Accent homographs (valid Portuguese verbs/nouns without accents)
            "Eu analise, duvida, publica, numero, calculo, fabrica, critica, pratica, inicia, negocio, copia, valida, continua, secretaria, sabia, seria e media.",
            // Minimal pairs & transposition pairs
            "O barco encostou no braço do rio; a pedra causou perda no preço que eu perco, mas eles foram pela forma mais perto do prato preto.",
            "Sem poder evitar o fruto podre nem o furto, a calma que clama na triagem aumenta a tiragem da corrente coerente que vai contatar e contratar.",
            // Proper nouns, brands, acronyms, URLs, emails, code tokens, hyphens
            "Em São Paulo e Brasília usamos WordCraft, Firefox, GitHub, TypeScript e Rust com suporte a WASM, HTTP, JSON, PDF, LGPD e ABNT.",
            "Veja https://example.com/proejto/docuemnto, escreva para equipe@proejto.com ou rode `proejto_local` e v2proejto ou sub-proejto.",
        ];

        for para in paragraphs {
            let findings = check_paragraph(para, pt);
            assert!(
                findings.is_empty(),
                "unexpected false positives in {para:?}: {findings:?}"
            );
        }
    }

    #[test]
    fn pt_br_symspell_respects_personal_dictionary_and_avoids_duplicate_spans() {
        let mut engine = AnalysisEngine::new();
        let ignored = IgnoredIssueSet::new();
        let guide = StyleGuide::new();

        // 1. PersonalDictionary suppresses a PT-BR SymSpell hit.
        let mut doc = Document::new();
        assert!(doc.set_text("Vamos testar o proejto hoje.").is_ok());

        let empty_dict = PersonalDictionary::new();
        let report_without_dict = engine.analyze(
            &doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &empty_dict,
            &ignored,
            &guide,
        );
        assert!(report_without_dict.is_ok());
        if let Ok(report) = report_without_dict {
            assert!(
                report.issues.iter().any(|i| i.rule_id == "proof.spelling"
                    && i.replacements.first().map(|r| r.text.as_str()) == Some("projeto")),
                "expected proejto -> projeto without personal dict: {:?}",
                report.issues
            );
        }

        let mut custom_dict = PersonalDictionary::new();
        assert!(custom_dict.add("proejto").is_ok());
        let report_with_dict = engine.analyze(
            &doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &custom_dict,
            &ignored,
            &guide,
        );
        assert!(report_with_dict.is_ok());
        if let Ok(report) = report_with_dict {
            assert!(
                !report.issues.iter().any(|i| i.rule_id == "proof.spelling"),
                "personal dictionary should suppress proejto: {:?}",
                report.issues
            );
        }

        // 2. Accent traps (`reuniao`, `relatorio`) produce a single non-duplicated issue per span.
        let mut accent_doc = Document::new();
        assert!(
            accent_doc
                .set_text("A reuniao sobre o relatorio foi adiada.")
                .is_ok()
        );
        let accent_report = engine.analyze(
            &accent_doc,
            Some("pt-BR"),
            WritingGoals::default(),
            &empty_dict,
            &ignored,
            &guide,
        );
        assert!(accent_report.is_ok());
        if let Ok(report) = accent_report {
            let mut spans = HashSet::new();
            for issue in &report.issues {
                let inserted = spans.insert((issue.span.start(), issue.span.end()));
                assert!(
                    inserted,
                    "duplicate issue emitted on same span {:?}: {:?}",
                    issue.span, report.issues
                );
            }
            assert!(
                report
                    .issues
                    .iter()
                    .any(|i| i.replacements.first().map(|r| r.text.as_str()) == Some("reunião")),
                "expected reuniao -> reunião: {:?}",
                report.issues
            );
            assert!(
                report
                    .issues
                    .iter()
                    .any(|i| i.replacements.first().map(|r| r.text.as_str()) == Some("relatório")),
                "expected relatorio -> relatório: {:?}",
                report.issues
            );
        }
    }

    #[test]
    fn pt_br_lexicon_integrity_and_size() {
        let mut unique = HashSet::new();
        for &w in pt_br_lexicon::PT_BR_SUGGEST_WORDS
            .iter()
            .chain(pt_br_lexicon::PT_BR_KNOWN_FORMS.iter())
        {
            assert!(!w.is_empty(), "empty word in pt_br_lexicon");
            assert_eq!(w, w.to_lowercase(), "non-lowercase word in lexicon: {w:?}");
            assert!(
                unique.insert(w),
                "duplicate word across pt_br_lexicon tiers: {w:?}"
            );
        }
        assert!(
            unique.len() >= 1_500,
            "expected compact lexicon >= 1500 words, got {}",
            unique.len()
        );
        assert!(PT_SYMSPELL.words.contains("projeto"));
        assert!(PT_SYMSPELL.words.contains("reunião"));
        assert!(PT_SYMSPELL.words.contains("relatório"));
        assert!(!PT_SYMSPELL.words.contains("proejto"));
        assert!(!PT_SYMSPELL.words.contains("docuemnto"));
        assert!(!PT_SYMSPELL.words.contains("trablho"));
        assert!(!PT_SYMSPELL.words.contains("obrigdo"));
    }

    #[test]
    fn pt_br_symspell_paragraph_finds_every_typo() {
        let pt = ProofLang::from_tag(Some("pt-BR"));
        // Warm the LazyLock index so the second call exercises the cached path.
        let _ = check_paragraph("Aquecimento do proejto.", pt);
        let sample = "Precisamos revisar o proejto e o docuemnto antes da reuniao para corrigir o probelma do contarto e enviar a mensgaem com o relatroio atualizado.";
        let findings = check_paragraph(sample, pt);
        assert_eq!(findings.len(), 7, "findings={findings:?}");
        // Cached path must be deterministic.
        assert_eq!(findings, check_paragraph(sample, pt));
    }

    #[test]
    fn typo_tables_have_unique_keys() {
        for (name, table) in [
            ("PT_TYPOS", super::PT_TYPOS),
            ("EN_TYPOS", super::EN_TYPOS),
            ("ES_TYPOS", super::ES_TYPOS),
        ] {
            let mut seen = std::collections::HashSet::new();
            for (typo, _) in table {
                assert!(
                    seen.insert(typo.to_lowercase()),
                    "{name} has duplicate key `{typo}`"
                );
            }
        }
    }
}
