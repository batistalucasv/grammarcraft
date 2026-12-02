use craft_proof::ProofLang;
use grammarcraft_core::{
    Confidence, Context, Formality, IssueCategory, Purpose, Replacement, Severity, WritingGoals,
};

use crate::RawFinding;
use crate::case_fold::CaseFolded;
use crate::clarity::{is_portuguese, is_spanish, is_word_boundary, match_initial_case, word_spans};

const EN_CONJUNCTIVE_ADVERBS: &[(&str, &str)] = &[
    ("however", "However"),
    ("therefore", "Therefore"),
    ("moreover", "Moreover"),
    ("furthermore", "Furthermore"),
];

const EN_SENTENCE_INITIAL_CONJUNCTIVE_ADVERBS: &[(&str, Confidence)] = &[
    ("However", Confidence::Medium),
    ("Therefore", Confidence::High),
    ("Moreover", Confidence::High),
    ("Furthermore", Confidence::High),
    ("Meanwhile", Confidence::Medium),
    ("Consequently", Confidence::High),
];

const EN_HOWEVER_DEGREE_OR_MANNER_NEXT: &[&str] = &[
    "hard",
    "much",
    "many",
    "few",
    "little",
    "long",
    "far",
    "fast",
    "soon",
    "late",
    "early",
    "often",
    "well",
    "bad",
    "badly",
    "good",
    "great",
    "small",
    "large",
    "big",
    "high",
    "low",
    "deep",
    "wide",
    "old",
    "young",
    "new",
    "strange",
    "odd",
    "true",
    "clear",
    "simple",
    "complex",
    "difficult",
    "easy",
    "important",
    "unlikely",
    "likely",
    "painful",
    "slow",
    "quick",
    "quickly",
    "carefully",
    "briefly",
    "closely",
    "strongly",
    "quietly",
    "loudly",
    "near",
    "close",
    "is",
    "was",
    "means",
    "and",
    "or",
];

const EN_ADVERB_META_NEXT: &[&str] = &["is", "was", "means", "and", "or"];

const EN_ABBREV_PREFIXES: &[&str] = &["mr", "mrs", "ms", "dr", "prof", "st", "vs", "etc"];

const EN_ARTICLE_SKIP_NEXT: &[&str] = &[
    "and", "or", "to", "is", "are", "was", "were", "has", "had", "can", "will", "may", "in", "on",
    "at", "of", "for", "with", "by", "from", "as", "than", "if", "equals", "plus", "minus",
    "times", "over", "under", "into", "onto", "upon", "about", "around", "until", "unless",
];

const EN_LABEL_PREFIX_WORDS: &[&str] = &[
    "option", "part", "section", "grade", "type", "class", "vitamin", "appendix", "plan", "item",
    "step", "group", "phase", "tier", "level", "point", "case", "set", "box", "unit", "room",
    "gate", "table", "figure", "column", "row", "node", "track", "version", "model", "series",
    "category", "block", "lane", "zone", "letter", "variable",
];

const EN_SILENT_H_WORDS: &[&str] = &[
    "hour",
    "hours",
    "hourly",
    "hourglass",
    "honest",
    "honestly",
    "honesty",
    "honor",
    "honors",
    "honored",
    "honoring",
    "honorable",
    "honorary",
    "honour",
    "honours",
    "honoured",
    "honouring",
    "honourable",
    "honourary",
    "heir",
    "heirs",
    "heiress",
    "heirloom",
];

const EN_CONSONANT_U_PREFIXES: &[&str] = &[
    "univers", "uniform", "unicorn", "unicycle", "unilater", "unanim", "union", "uniqu", "user",
    "use", "used", "useful", "useless", "usual", "utensil", "utilit", "utiliz", "utopi", "ukulele",
    "ukrain", "uranium", "urolog",
];

const EN_CONSONANT_U_EXACT: &[&str] = &[
    "unit", "units", "unitary", "unite", "united", "unites", "uniting", "unity", "usurp", "usurps",
    "usurped",
];

const EN_CONSONANT_EU_WORDS: &[&str] = &[
    "europe",
    "european",
    "europeans",
    "euro",
    "euros",
    "eulogy",
    "eulogies",
    "euphemism",
    "euphemisms",
    "euphoria",
    "euphoric",
    "eurasia",
    "eurasian",
    "euclid",
    "euclidean",
    "euthanasia",
    "ewe",
    "ewer",
];

const EN_MODALS: &[&str] = &[
    "can",
    "could",
    "will",
    "would",
    "shall",
    "should",
    "may",
    "might",
    "must",
    "cannot",
    "can't",
    "couldn't",
    "won't",
    "wouldn't",
    "shan't",
    "shouldn't",
    "mightn't",
    "mustn't",
];

const EN_OF_MODALS: &[&str] = &["could", "should", "would", "must", "might"];

const EN_OF_EXCEPTIONS: &[&str] = &[
    "course",
    "necessity",
    "itself",
    "himself",
    "herself",
    "themselves",
    "yourself",
    "yourselves",
    "ourselves",
    "myself",
];

const EN_SAW_OBJECT_EXCEPTIONS: &[&str] = &[
    "wood", "lumber", "timber", "log", "logs", "tree", "trees", "branch", "branches", "plank",
    "planks", "board", "boards", "pipe", "pipes", "metal", "bone", "bones", "off", "through",
    "down", "apart", "in",
];

const EN_MODAL_PAST_VERBS: &[(&str, &str)] = &[
    ("went", "go"),
    ("saw", "see"),
    ("wrote", "write"),
    ("spoke", "speak"),
    ("took", "take"),
    ("gave", "give"),
    ("knew", "know"),
    ("came", "come"),
    ("ate", "eat"),
    ("drank", "drink"),
    ("sang", "sing"),
    ("rang", "ring"),
    ("swam", "swim"),
    ("began", "begin"),
    ("broke", "break"),
    ("chose", "choose"),
    ("drove", "drive"),
    ("flew", "fly"),
    ("forgot", "forget"),
    ("froze", "freeze"),
    ("grew", "grow"),
    ("hid", "hide"),
    ("rode", "ride"),
    ("shook", "shake"),
    ("stole", "steal"),
    ("swore", "swear"),
    ("threw", "throw"),
    ("woke", "wake"),
    ("wore", "wear"),
    ("did", "do"),
    ("was", "be"),
    ("had", "have"),
];

const EN_COMPARATIVE_ADJS: &[&str] = &[
    "better",
    "worse",
    "lesser",
    "further",
    "farther",
    "easier",
    "harder",
    "faster",
    "slower",
    "taller",
    "shorter",
    "smaller",
    "larger",
    "bigger",
    "older",
    "younger",
    "newer",
    "higher",
    "lower",
    "stronger",
    "weaker",
    "louder",
    "quieter",
    "cleaner",
    "clearer",
    "closer",
    "deeper",
    "wider",
    "longer",
    "warmer",
    "cooler",
    "hotter",
    "colder",
    "brighter",
    "darker",
    "cheaper",
    "richer",
    "poorer",
    "safer",
    "simpler",
    "smarter",
    "quicker",
    "sooner",
    "later",
    "earlier",
    "nicer",
    "kinder",
    "greater",
    "fewer",
    "happier",
    "sadder",
    "heavier",
    "lighter",
    "prettier",
    "uglier",
    "busier",
    "funnier",
    "angrier",
    "luckier",
    "wealthier",
    "healthier",
];

const EN_SUPERLATIVE_ADJS: &[&str] = &[
    "best",
    "worst",
    "least",
    "furthest",
    "farthest",
    "easiest",
    "hardest",
    "fastest",
    "slowest",
    "tallest",
    "shortest",
    "smallest",
    "largest",
    "biggest",
    "oldest",
    "youngest",
    "newest",
    "highest",
    "lowest",
    "strongest",
    "weakest",
    "loudest",
    "quietest",
    "cleanest",
    "clearest",
    "closest",
    "deepest",
    "widest",
    "longest",
    "warmest",
    "coolest",
    "hottest",
    "coldest",
    "brightest",
    "darkest",
    "cheapest",
    "richest",
    "poorest",
    "safest",
    "simplest",
    "smartest",
    "quickest",
    "soonest",
    "latest",
    "earliest",
    "nicest",
    "kindest",
    "greatest",
    "fewest",
    "happiest",
    "saddest",
    "heaviest",
    "lightest",
    "prettiest",
    "ugliest",
    "busiest",
    "funniest",
    "angriest",
    "luckiest",
    "wealthiest",
    "healthiest",
];

const EN_NEG_CONTRACTION_PAIRS: &[(&str, &str)] = &[
    ("don't", "do"),
    ("doesn't", "does"),
    ("didn't", "did"),
    ("can't", "can"),
    ("cannot", "can"),
    ("couldn't", "could"),
    ("won't", "will"),
    ("wouldn't", "would"),
    ("shouldn't", "should"),
    ("haven't", "have"),
    ("hasn't", "has"),
    ("hadn't", "had"),
    ("isn't", "is"),
    ("aren't", "are"),
    ("wasn't", "was"),
    ("weren't", "were"),
    ("ain't", "have"),
];

const EN_NEG_TWO_WORD_AUX: &[(&str, &str)] = &[
    ("do", "not"),
    ("does", "not"),
    ("did", "not"),
    ("could", "not"),
    ("will", "not"),
    ("would", "not"),
    ("should", "not"),
    ("have", "not"),
    ("has", "not"),
    ("had", "not"),
    ("is", "not"),
    ("are", "not"),
    ("was", "not"),
    ("were", "not"),
];

const EN_NEG_TRANSITIVE_VERBS: &[&str] = &[
    "have", "has", "had", "got", "get", "see", "seen", "saw", "know", "knew", "want", "need",
    "find", "found", "give", "gave", "given", "take", "took", "taken", "make", "made", "do", "did",
    "done", "eat", "ate", "eaten", "buy", "bought", "hear", "heard", "feel", "felt", "use", "used",
    "leave", "left", "owe", "owed", "own", "owned", "bring", "brought", "send", "sent", "keep",
    "kept", "hold", "held", "show", "shown", "pay", "paid", "lose", "lost", "win", "won", "read",
    "write", "wrote", "written", "tell", "told",
];

const EN_NO_IDIOM_AFTER: &[&str] = &["matter", "longer", "doubt", "wonder", "sooner"];

const EN_UNAMBIGUOUS_CONTRACTIONS: &[(&str, &str)] = &[
    ("dont", "don't"),
    ("cant", "can't"),
    ("wont", "won't"),
    ("didnt", "didn't"),
    ("isnt", "isn't"),
    ("arent", "aren't"),
    ("wasnt", "wasn't"),
    ("werent", "weren't"),
    ("youre", "you're"),
    ("theyre", "they're"),
    ("hes", "he's"),
    ("shes", "she's"),
];

const EN_COUNTABLE_PLURALS: &[&str] = &[
    "apples",
    "books",
    "bugs",
    "changes",
    "clicks",
    "days",
    "errors",
    "files",
    "hours",
    "issues",
    "items",
    "lines",
    "minutes",
    "mistakes",
    "options",
    "pages",
    "people",
    "problems",
    "sentences",
    "steps",
    "tests",
    "users",
    "warnings",
    "words",
];

const PT_CRASE_RULES: &[(&str, &str, &str, &str)] = &[
    (
        "a medida que",
        "a medida que",
        "à medida que",
        "Locuções conjuntivas proporcionais femininas exigem crase (`à medida que`).",
    ),
    (
        "a proporção que",
        "a proporção que",
        "à proporção que",
        "Locuções proporcionais exigem crase (`à proporção que`).",
    ),
    (
        "à partir",
        "à partir",
        "a partir",
        "Não se usa crase antes de verbo no infinitivo (`a partir`).",
    ),
    (
        "dia à dia",
        "dia à dia",
        "dia a dia",
        "Expressões com palavras repetidas não levam crase (`dia a dia`).",
    ),
    (
        "frente à frente",
        "frente à frente",
        "frente a frente",
        "Expressões com palavras repetidas não levam crase (`frente a frente`).",
    ),
    (
        "lado à lado",
        "lado à lado",
        "lado a lado",
        "Expressões com palavras repetidas não levam crase (`lado a lado`).",
    ),
    (
        "cara à cara",
        "cara à cara",
        "cara a cara",
        "Expressões com palavras repetidas não levam crase (`cara a cara`).",
    ),
    (
        "gota à gota",
        "gota à gota",
        "gota a gota",
        "Expressões com palavras repetidas não levam crase (`gota a gota`).",
    ),
];

const PT_TIME_UNITS: &[&str] = &["anos", "meses", "dias", "semanas", "horas", "minutos"];
const PT_COUNT_WORDS: &[&str] = &[
    "dois", "duas", "três", "quatro", "cinco", "seis", "sete", "oito", "nove", "dez", "muitos",
    "muitas", "vários", "várias", "alguns", "algumas", "poucos", "poucas",
];

const PT_POR_INFINITIVES: &[&str] = &[
    "pôr", "compor", "dispor", "expor", "impor", "propor", "repor", "supor", "opor", "depor",
];

const PT_NON_INFINITIVE_WORDS: &[&str] = &[
    "lugar",
    "mar",
    "par",
    "lar",
    "bar",
    "ar",
    "altar",
    "exemplar",
    "celular",
    "dólar",
    "açúcar",
    "âmbar",
    "popular",
    "regular",
    "singular",
    "particular",
    "familiar",
    "escolar",
    "solar",
    "lunar",
    "linear",
    "circular",
    "similar",
    "militar",
    "auxiliar",
    "titular",
    "mulher",
    "colher",
    "talher",
    "cadáver",
    "caráter",
    "líder",
    "câncer",
    "revólver",
    "mártir",
    "prazer",
    "lazer",
    "qualquer",
    "sequer",
    "devagar",
];

const PT_SHORT_INFINITIVES: &[&str] = &["ir", "dar", "ver", "ler", "ter", "ser", "vir", "rir"];

const PT_ONDE_AONDE_PATTERNS: &[(&str, &str, &str, &str)] = &[
    (
        "onde vai",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde vão",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde vamos",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde irei",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde irá",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde irão",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde iremos",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde você vai",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde vocês vão",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde ele vai",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde ela vai",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde eles vão",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde elas vão",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde chegou",
        "onde",
        "aonde",
        "Com verbo de movimento (`chegar`), use `aonde`.",
    ),
    (
        "onde chegaram",
        "onde",
        "aonde",
        "Com verbo de movimento (`chegar`), use `aonde`.",
    ),
    (
        "onde chegamos",
        "onde",
        "aonde",
        "Com verbo de movimento (`chegar`), use `aonde`.",
    ),
    (
        "onde quer ir",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde quer chegar",
        "onde",
        "aonde",
        "Com verbo de movimento (`chegar`), use `aonde`.",
    ),
    (
        "onde pretende ir",
        "onde",
        "aonde",
        "Com verbo de movimento (`ir`), use `aonde`.",
    ),
    (
        "onde pretende chegar",
        "onde",
        "aonde",
        "Com verbo de movimento (`chegar`), use `aonde`.",
    ),
    (
        "aonde ficam",
        "aonde",
        "onde",
        "Com verbo estático (`ficar`), use `onde`.",
    ),
    (
        "aonde estão",
        "aonde",
        "onde",
        "Com verbo estático (`estar`), use `onde`.",
    ),
    (
        "aonde estamos",
        "aonde",
        "onde",
        "Com verbo estático (`estar`), use `onde`.",
    ),
    (
        "aonde estou",
        "aonde",
        "onde",
        "Com verbo estático (`estar`), use `onde`.",
    ),
    (
        "aonde estava",
        "aonde",
        "onde",
        "Com verbo estático (`estar`), use `onde`.",
    ),
    (
        "aonde estavam",
        "aonde",
        "onde",
        "Com verbo estático (`estar`), use `onde`.",
    ),
    (
        "aonde mora",
        "aonde",
        "onde",
        "Com verbo estático (`morar`), use `onde`.",
    ),
    (
        "aonde moram",
        "aonde",
        "onde",
        "Com verbo estático (`morar`), use `onde`.",
    ),
    (
        "aonde moro",
        "aonde",
        "onde",
        "Com verbo estático (`morar`), use `onde`.",
    ),
    (
        "aonde vive",
        "aonde",
        "onde",
        "Com verbo estático (`viver`), use `onde`.",
    ),
    (
        "aonde vivem",
        "aonde",
        "onde",
        "Com verbo estático (`viver`), use `onde`.",
    ),
    (
        "aonde trabalha",
        "aonde",
        "onde",
        "Com verbo estático (`trabalhar`), use `onde`.",
    ),
    (
        "aonde trabalham",
        "aonde",
        "onde",
        "Com verbo estático (`trabalhar`), use `onde`.",
    ),
    (
        "aonde estuda",
        "aonde",
        "onde",
        "Com verbo estático (`estudar`), use `onde`.",
    ),
    (
        "aonde estudam",
        "aonde",
        "onde",
        "Com verbo estático (`estudar`), use `onde`.",
    ),
    (
        "aonde nasceu",
        "aonde",
        "onde",
        "Com verbo estático (`nascer`), use `onde`.",
    ),
    (
        "aonde nasceram",
        "aonde",
        "onde",
        "Com verbo estático (`nascer`), use `onde`.",
    ),
    (
        "aonde se encontra",
        "aonde",
        "onde",
        "Com verbo estático (`encontrar-se`), use `onde`.",
    ),
];

const PT_MEIA_ADVERBIO_ADJS: &[&str] = &[
    "cansada",
    "triste",
    "confusa",
    "estranha",
    "tonta",
    "nervosa",
    "preocupada",
    "ocupada",
    "perdida",
    "chateada",
    "atrasada",
    "doida",
    "maluca",
    "louca",
    "doente",
    "aberta",
    "fechada",
    "parada",
    "calada",
    "pálida",
    "palida",
    "acordada",
    "desanimada",
    "empolgada",
    "confiante",
    "sonolenta",
    "exausta",
    "preguiçosa",
    "agitada",
    "quieta",
    "distraída",
    "entusiasmada",
    "insegura",
    "aliviada",
    "curiosa",
    "desconfiada",
    "assustada",
    "indecisa",
    "irritada",
    "surpresa",
    "tímida",
    "bêbada",
    "enjoada",
];

const PT_PARA_MIM_PREDICATE_GUARDS: &[&str] = &[
    "difícil",
    "dificil",
    "fácil",
    "facil",
    "impossível",
    "impossivel",
    "possível",
    "possivel",
    "importante",
    "melhor",
    "pior",
    "bom",
    "ruim",
    "questão",
    "questao",
    "pena",
    "duro",
    "complicado",
    "simples",
    "raro",
    "tarde",
    "cedo",
    "normal",
    "natural",
    "estranho",
    "ótimo",
    "otimo",
    "péssimo",
    "pessimo",
    "necessário",
    "necessario",
    "suficiente",
    "claro",
    "óbvio",
    "obvio",
    "perigoso",
    "seguro",
    "útil",
    "util",
    "inútil",
    "inutil",
];

const PT_IMPERSONAL_HAVER_AUX: &[(&str, &str, &str)] = &[
    ("devem haver", "devem", "deve"),
    ("podem haver", "podem", "pode"),
    ("vão haver", "vão", "vai"),
    ("costumam haver", "costumam", "costuma"),
];

const ES_DEQUEISMO_VERBS: &[&str] = &["pienso", "creo", "opino", "considero", "digo"];

const ES_A_NIVEL_DE_PHYSICAL: &[&str] = &[
    "suelo",
    "tierra",
    "piso",
    "calle",
    "mar",
    "agua",
    "superficie",
];

const ES_CONTRA_CORRELATIVES: &[(&str, &str)] = &[
    ("contra más", "cuanto más"),
    ("contra menos", "cuanto menos"),
    ("contra mayor", "cuanto mayor"),
    ("contra menor", "cuanto menor"),
    ("contra antes", "cuanto antes"),
    ("contra mejor", "cuanto mejor"),
    ("contra peor", "cuanto peor"),
];

const ES_POSSESSIVE_ADVERB_RULES: &[(&str, &str)] = &[
    ("detrás mío", "detrás de mí"),
    ("delante mío", "delante de mí"),
    ("encima mío", "encima de mí"),
    ("debajo mío", "debajo de mí"),
    ("detrás tuyo", "detrás de ti"),
    ("delante tuyo", "delante de ti"),
    ("encima tuyo", "encima de ti"),
    ("debajo tuyo", "debajo de ti"),
];

const ES_IMPERSONAL_HABER_AUX: &[(&str, &str, &str)] = &[
    ("pueden haber", "pueden", "puede"),
    ("deben haber", "deben", "debe"),
    ("suelen haber", "suelen", "suele"),
    ("van a haber", "van", "va"),
];

pub(crate) fn check_paragraph(
    para_text: &str,
    lang: ProofLang,
    goals: WritingGoals,
) -> Vec<RawFinding> {
    let folded = CaseFolded::new(para_text);
    let mut out = Vec::new();
    if is_portuguese(lang) {
        check_pt_crase(para_text, &folded, &mut out);
        check_pt_existential(para_text, &folded, &mut out);
        check_pt_mechanics(para_text, &folded, &mut out);
    } else if is_spanish(lang) {
        check_es_dequeismo(para_text, &folded, &mut out);
        check_es_existential(para_text, &folded, &mut out);
        check_es_mechanics(para_text, &folded, &mut out);
    } else if lang.is_english() {
        check_en_comma_splices(para_text, &folded, goals, &mut out);
        check_en_agreement(para_text, &mut out);
        check_en_less_fewer(para_text, &mut out);
        check_en_indefinite_articles(para_text, lang, &mut out);
        check_en_modal_verb_mistakes(para_text, &mut out);
        check_en_double_comparatives(para_text, &mut out);
        check_en_double_negatives(para_text, goals, &mut out);
        check_en_missing_apostrophes(para_text, &mut out);
        check_en_conjunctive_adverb_commas(para_text, &mut out);
    }
    out
}

fn check_en_comma_splices(
    para_text: &str,
    folded: &CaseFolded,
    goals: WritingGoals,
    out: &mut Vec<RawFinding>,
) {
    let lower = folded.as_str();
    let relaxed = (goals.context == Context::Creative || goals.purpose == Purpose::Narrate)
        && goals.formality == Formality::Informal;
    let severity = if relaxed {
        Severity::Suggestion
    } else {
        Severity::Warning
    };
    for &(adv, cap_adv) in EN_CONJUNCTIVE_ADVERBS {
        let needle = format!(", {adv}, ");
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(&needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            if let Some((orig_start, orig_end)) = folded.map_range(para_text, start, end) {
                let before_ok = para_text
                    .get(..orig_start)
                    .and_then(|s| s.chars().next_back())
                    .is_some_and(char::is_alphanumeric);
                let after_ok = para_text
                    .get(orig_end..)
                    .and_then(|s| s.chars().next())
                    .is_some_and(char::is_alphabetic);
                if before_ok && after_ok {
                    out.push(RawFinding {
                        rule_id: "grammar.comma_splice",
                        category: IssueCategory::SpellingAndGrammar,
                        severity,
                        confidence: Confidence::Medium,
                        rel_start: orig_start,
                        rel_end: orig_end,
                        title: "Possible comma splice".to_owned(),
                        explanation: format!(
                            "A comma before `{adv}` between independent clauses often creates a comma splice; use `; {adv}, ` or start a new sentence."
                        ),
                        replacements: vec![
                            Replacement::new(format!("; {adv}, ")),
                            Replacement::new(format!(". {cap_adv}, ")),
                        ],
                    });
                }
            }
            cursor = end;
        }
    }
}

fn check_en_agreement(para_text: &str, out: &mut Vec<RawFinding>) {
    let spans = word_spans(para_text);
    for idx in 0..spans.len() {
        let head = spans[idx].2.to_lowercase();
        let pattern_len = if head == "the"
            && spans
                .get(idx + 1)
                .is_some_and(|w| w.2.eq_ignore_ascii_case("list"))
            && spans
                .get(idx + 2)
                .is_some_and(|w| w.2.eq_ignore_ascii_case("of"))
        {
            Some((
                3usize,
                "Use singular verb `is` with singular subject `the list`.",
            ))
        } else if head == "each"
            && spans
                .get(idx + 1)
                .is_some_and(|w| w.2.eq_ignore_ascii_case("of"))
            && spans
                .get(idx + 2)
                .is_some_and(|w| w.2.eq_ignore_ascii_case("the"))
        {
            Some((
                3usize,
                "Use singular verb `is` after singular pronoun `each`.",
            ))
        } else if head == "neither"
            && spans
                .get(idx + 1)
                .is_some_and(|w| w.2.eq_ignore_ascii_case("of"))
        {
            Some((
                2usize,
                "In formal prose, `neither of ...` takes singular `is`.",
            ))
        } else {
            None
        };

        let Some((prefix_words, explanation)) = pattern_len else {
            continue;
        };
        let search_start = idx + prefix_words;
        let search_end = (search_start + 4).min(spans.len());
        for &(a_start, a_end, orig) in spans.get(search_start..search_end).unwrap_or(&[]) {
            let lower_cand = orig.to_lowercase();
            if matches!(lower_cand.as_str(), "and" | "who" | "that" | "which" | "is") {
                break;
            }
            if lower_cand == "are" {
                out.push(RawFinding {
                    rule_id: "grammar.subject_verb_agreement",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: a_start,
                    rel_end: a_end,
                    title: "Subject-verb agreement".to_owned(),
                    explanation: explanation.to_owned(),
                    replacements: vec![Replacement::new(match_initial_case(orig, "is"))],
                });
                break;
            }
        }
    }
}

fn check_en_less_fewer(para_text: &str, out: &mut Vec<RawFinding>) {
    let spans = word_spans(para_text);
    for pair in spans.windows(2) {
        let (l_start, l_end, less_word) = pair[0];
        let (n_start, _, noun_word) = pair[1];
        if !less_word.eq_ignore_ascii_case("less") {
            continue;
        }
        let gap_ok = para_text
            .get(l_end..n_start)
            .is_some_and(|g| !g.is_empty() && g.chars().all(|c| c == ' '));
        if !gap_ok {
            continue;
        }
        let noun_lower = noun_word.to_lowercase();
        if EN_COUNTABLE_PLURALS.contains(&noun_lower.as_str()) {
            out.push(RawFinding {
                rule_id: "grammar.less_vs_fewer",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: l_start,
                rel_end: l_end,
                title: "Countable noun quantifier".to_owned(),
                explanation: format!(
                    "Use `fewer` instead of `less` before countable noun `{noun_word}`."
                ),
                replacements: vec![Replacement::new(match_initial_case(less_word, "fewer"))],
            });
        }
    }
}

fn check_pt_crase(para_text: &str, folded: &CaseFolded, out: &mut Vec<RawFinding>) {
    let lower = folded.as_str();
    for &(needle, target_sub, replacement, explanation) in PT_CRASE_RULES {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            if is_word_boundary(lower, start, end)
                && let Some(sub_rel) = needle.find(target_sub)
            {
                let t_start = start + sub_rel;
                let t_end = t_start + target_sub.len();
                if let Some((orig_start, orig_end, orig)) =
                    folded.map_slice(para_text, t_start, t_end)
                {
                    out.push(RawFinding {
                        rule_id: "grammar.pt_crase",
                        category: IssueCategory::SpellingAndGrammar,
                        severity: Severity::Warning,
                        confidence: Confidence::High,
                        rel_start: orig_start,
                        rel_end: orig_end,
                        title: "Uso da crase".to_owned(),
                        explanation: explanation.to_owned(),
                        replacements: vec![Replacement::new(match_initial_case(orig, replacement))],
                    });
                }
            }
            cursor = end;
        }
    }
}

fn check_pt_existential(para_text: &str, folded: &CaseFolded, out: &mut Vec<RawFinding>) {
    let lower = folded.as_str();
    let mut cursor = 0usize;
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find("houveram")) {
        let start = cursor + rel;
        let end = start + "houveram".len();
        let tail_ok = lower
            .get(end..)
            .is_some_and(|rest| !rest.trim_start().starts_with("por bem"));
        if is_word_boundary(lower, start, end)
            && tail_ok
            && let Some((orig_start, orig_end, orig)) = folded.map_slice(para_text, start, end)
        {
            out.push(RawFinding {
                rule_id: "grammar.pt_existential",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: orig_start,
                rel_end: orig_end,
                title: "Verbo impessoal `haver`".to_owned(),
                explanation: "No sentido de existir, o verbo `haver` é impessoal e fica no singular (`houve`).".to_owned(),
                replacements: vec![Replacement::new(match_initial_case(orig, "houve"))],
            });
        }
        cursor = end;
    }

    let tokens = raw_space_tokens(para_text);
    for win in tokens.windows(3) {
        let (f_start, f_end, verb) = win[0];
        let (_, _, mid) = win[1];
        let (_, _, unit) = win[2];
        if !verb.eq_ignore_ascii_case("fazem") {
            continue;
        }
        let mid_lower = mid.to_lowercase();
        let unit_lower = unit
            .trim_end_matches(['.', ',', ';', '!', '?'])
            .to_lowercase();
        let is_count =
            mid.chars().all(|c| c.is_ascii_digit()) || PT_COUNT_WORDS.contains(&mid_lower.as_str());
        if is_count && PT_TIME_UNITS.contains(&unit_lower.as_str()) {
            out.push(RawFinding {
                rule_id: "grammar.pt_existential",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: f_start,
                rel_end: f_end,
                title: "Verbo impessoal `fazer`".to_owned(),
                explanation: "Indicando tempo decorrido, o verbo `fazer` é impessoal e permanece no singular (`faz`).".to_owned(),
                replacements: vec![Replacement::new(match_initial_case(verb, "faz"))],
            });
        }
    }
}

fn check_es_dequeismo(para_text: &str, folded: &CaseFolded, out: &mut Vec<RawFinding>) {
    let lower = folded.as_str();
    for &verb in ES_DEQUEISMO_VERBS {
        let needle = format!("{verb} de que");
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(&needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            if is_word_boundary(lower, start, end) {
                let de_que_start = start + verb.len() + 1;
                if let Some((orig_start, orig_end, orig)) =
                    folded.map_slice(para_text, de_que_start, end)
                {
                    out.push(RawFinding {
                        rule_id: "grammar.es_dequeismo",
                        category: IssueCategory::SpellingAndGrammar,
                        severity: Severity::Warning,
                        confidence: Confidence::High,
                        rel_start: orig_start,
                        rel_end: orig_end,
                        title: "Posible dequeísmo".to_owned(),
                        explanation: format!(
                            "El verbo `{verb}` introduce subordinadas con `que`, sin la preposición `de` (`{verb} que`)."
                        ),
                        replacements: vec![Replacement::new(match_initial_case(orig, "que"))],
                    });
                }
            }
            cursor = end;
        }
    }
}

fn check_es_existential(para_text: &str, folded: &CaseFolded, out: &mut Vec<RawFinding>) {
    let lower = folded.as_str();
    let mut cursor = 0usize;
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find("hubieron")) {
        let start = cursor + rel;
        let end = start + "hubieron".len();
        let next_word = lower
            .get(end..)
            .and_then(|rest| rest.split_whitespace().next())
            .map(|w| w.trim_end_matches(|c: char| !c.is_alphabetic()))
            .unwrap_or("");
        let looks_participle = next_word.ends_with("ado")
            || next_word.ends_with("ido")
            || matches!(
                next_word,
                "hecho" | "visto" | "escrito" | "dicho" | "puesto"
            );
        if is_word_boundary(lower, start, end)
            && !looks_participle
            && let Some((orig_start, orig_end, orig)) = folded.map_slice(para_text, start, end)
        {
            out.push(RawFinding {
                rule_id: "grammar.es_existential",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: orig_start,
                rel_end: orig_end,
                title: "Uso impersonal de `haber`".to_owned(),
                explanation:
                    "Con valor existencial, `haber` es impersonal y se usa en singular (`hubo`)."
                        .to_owned(),
                replacements: vec![Replacement::new(match_initial_case(orig, "hubo"))],
            });
        }
        cursor = end;
    }
}

fn check_en_indefinite_articles(para_text: &str, lang: ProofLang, out: &mut Vec<RawFinding>) {
    let spans = word_spans(para_text);
    for idx in 0..spans.len().saturating_sub(1) {
        let Some(&(a_start, a_end, article)) = spans.get(idx) else {
            continue;
        };
        let Some(&(n_start, n_end, next_word)) = spans.get(idx + 1) else {
            continue;
        };
        if !(article.eq_ignore_ascii_case("a") || article.eq_ignore_ascii_case("an")) {
            continue;
        }
        if !is_plain_spaces(para_text, a_end, n_start)
            || is_in_backticks_or_url(para_text, a_start, n_end)
        {
            continue;
        }
        if article == "AN" {
            continue;
        }
        if article == "A" && !is_sentence_start(para_text, a_start) {
            continue;
        }
        if article == "a"
            && idx > 0
            && let Some(&(_, p_end, prev_word)) = spans.get(idx - 1)
            && is_plain_spaces(para_text, p_end, a_start)
            && EN_LABEL_PREFIX_WORDS.contains(&prev_word.to_lowercase().as_str())
        {
            continue;
        }
        let Some(wants_an) = en_starts_with_vowel_sound(next_word, lang) else {
            continue;
        };
        let expected = if wants_an { "an" } else { "a" };
        if !article.eq_ignore_ascii_case(expected) {
            let sound_kind = if wants_an {
                "vowel sound"
            } else {
                "consonant sound"
            };
            out.push(RawFinding {
                rule_id: "grammar.indefinite_article",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: a_start,
                rel_end: a_end,
                title: "Indefinite article".to_owned(),
                explanation: format!(
                    "Use `{expected}` before `{next_word}` because it starts with a {sound_kind}."
                ),
                replacements: vec![Replacement::new(match_initial_case(article, expected))],
            });
        }
    }
}

fn en_starts_with_vowel_sound(word: &str, lang: ProofLang) -> Option<bool> {
    if word.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let alpha_count = word.chars().filter(|c| c.is_alphabetic()).count();
    if alpha_count >= 2
        && word
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(char::is_uppercase)
    {
        return None;
    }
    if word.chars().next().is_some_and(|c| !c.is_alphabetic()) {
        return None;
    }

    let lower = word.to_lowercase();
    let first_part = lower.split('-').next().unwrap_or("");
    let base = first_part.split('\'').next().unwrap_or("");
    if base.chars().count() <= 1 || EN_ARTICLE_SKIP_NEXT.contains(&base) {
        return None;
    }
    if matches!(
        base,
        "historic" | "historical" | "historically" | "hotel" | "hotels" | "habitual"
    ) {
        return None;
    }
    if EN_SILENT_H_WORDS.contains(&base) {
        return Some(true);
    }
    if matches!(base, "herb" | "herbs" | "herbal" | "herbaceous") {
        return (lang == ProofLang::En).then_some(true);
    }
    if matches!(base, "one" | "ones" | "once" | "oneness")
        || EN_CONSONANT_U_EXACT.contains(&base)
        || EN_CONSONANT_U_PREFIXES
            .iter()
            .any(|prefix| base.starts_with(prefix))
        || EN_CONSONANT_EU_WORDS.contains(&base)
        || base.starts_with("euro")
        || base.starts_with("euph")
        || base.starts_with("eul")
    {
        return Some(false);
    }

    let first = base.chars().next()?;
    let second = base.chars().nth(1);
    match first {
        'a' | 'e' | 'i' | 'o' | 'u' => Some(true),
        'y' => second
            .is_some_and(|c| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u'))
            .then_some(false),
        'b'..='z' => Some(false),
        _ => None,
    }
}

fn check_en_modal_verb_mistakes(para_text: &str, out: &mut Vec<RawFinding>) {
    let spans = grammar_word_spans(para_text);
    for idx in 0..spans.len().saturating_sub(1) {
        let Some(&(m_start, m_end, modal)) = spans.get(idx) else {
            continue;
        };
        let Some(&(v_start, v_end, second)) = spans.get(idx + 1) else {
            continue;
        };
        if !is_plain_spaces(para_text, m_end, v_start)
            || is_in_backticks_or_url(para_text, m_start, v_end)
        {
            continue;
        }
        let modal_lower = normalize_word(modal);
        let second_lower = normalize_word(second);

        if EN_OF_MODALS.contains(&modal_lower.as_str()) && second_lower == "of" {
            let is_idiomatic_of = spans.get(idx + 2).is_some_and(|&(t_start, _, third)| {
                is_plain_spaces(para_text, v_end, t_start)
                    && EN_OF_EXCEPTIONS.contains(&normalize_word(third).as_str())
            });
            if !is_idiomatic_of {
                out.push(RawFinding {
                    rule_id: "grammar.modal_verb_form",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: v_start,
                    rel_end: v_end,
                    title: "Verb form after modal".to_owned(),
                    explanation: format!(
                        "Use `have` instead of `of` after modal `{modal}` (`{modal} have`)."
                    ),
                    replacements: vec![Replacement::new(match_initial_case(second, "have"))],
                });
            }
            continue;
        }

        if !EN_MODALS.contains(&modal_lower.as_str()) {
            continue;
        }
        let Some(&(_, base_verb)) = EN_MODAL_PAST_VERBS
            .iter()
            .find(|&&(past, _)| past == second_lower)
        else {
            continue;
        };
        if second_lower == "saw"
            && let Some(&(t_start, _, third)) = spans.get(idx + 2)
            && is_plain_spaces(para_text, v_end, t_start)
            && EN_SAW_OBJECT_EXCEPTIONS.contains(&normalize_word(third).as_str())
        {
            continue;
        }
        if second_lower == "had"
            && let Some(&(t_start, _, third)) = spans.get(idx + 2)
            && is_plain_spaces(para_text, v_end, t_start)
            && matches!(
                normalize_word(third).as_str(),
                "i" | "you" | "he" | "she" | "it" | "we" | "they" | "there"
            )
        {
            continue;
        }
        out.push(RawFinding {
            rule_id: "grammar.modal_verb_form",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: v_start,
            rel_end: v_end,
            title: "Verb form after modal".to_owned(),
            explanation: format!(
                "Use the base verb `{base_verb}` after modal `{modal}`, not past-tense `{second}`."
            ),
            replacements: vec![Replacement::new(match_initial_case(second, base_verb))],
        });
    }
}

fn check_en_double_comparatives(para_text: &str, out: &mut Vec<RawFinding>) {
    let spans = word_spans(para_text);
    for win in spans.windows(2) {
        let [(m_start, m_end, mod_word), (a_start, a_end, adj_word)] = *win else {
            continue;
        };
        if !is_plain_spaces(para_text, m_end, a_start)
            || is_in_backticks_or_url(para_text, m_start, a_end)
        {
            continue;
        }
        let mod_lower = mod_word.to_lowercase();
        let adj_lower = adj_word.to_lowercase();
        let is_pleonasm = (mod_lower == "more"
            && EN_COMPARATIVE_ADJS.contains(&adj_lower.as_str()))
            || (mod_lower == "most" && EN_SUPERLATIVE_ADJS.contains(&adj_lower.as_str()));
        if !is_pleonasm {
            continue;
        }
        let replacement = if mod_word.chars().next().is_some_and(char::is_uppercase) {
            match_initial_case(mod_word, &adj_lower)
        } else {
            adj_word.to_owned()
        };
        out.push(RawFinding {
            rule_id: "grammar.double_comparative",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: m_start,
            rel_end: a_end,
            title: "Double comparative or superlative".to_owned(),
            explanation: format!(
                "`{adj_word}` is already a comparative or superlative form; drop `{mod_word}` (`{replacement}`)."
            ),
            replacements: vec![Replacement::new(replacement)],
        });
    }
}

fn check_en_double_negatives(para_text: &str, goals: WritingGoals, out: &mut Vec<RawFinding>) {
    let relaxed = (goals.context == Context::Creative || goals.purpose == Purpose::Narrate)
        && goals.formality == Formality::Informal;
    let severity = if relaxed {
        Severity::Suggestion
    } else {
        Severity::Warning
    };
    let spans = grammar_word_spans(para_text);
    let mut idx = 0usize;
    while idx < spans.len() {
        let Some(&(a_start, a_end, a_word)) = spans.get(idx) else {
            break;
        };
        let a_lower = normalize_word(a_word);
        let aux_info = if let Some(&(_, pos_aux)) = EN_NEG_CONTRACTION_PAIRS
            .iter()
            .find(|&&(neg, _)| neg == a_lower)
        {
            Some((1usize, a_end, pos_aux))
        } else if let Some(&(b_start, b_end, b_word)) = spans.get(idx + 1)
            && is_plain_spaces(para_text, a_end, b_start)
            && let Some(&(first_word, _)) = EN_NEG_TWO_WORD_AUX.iter().find(|&&(first, second)| {
                first == a_lower && second == normalize_word(b_word).as_str()
            })
        {
            Some((2usize, b_end, first_word))
        } else {
            None
        };

        let Some((aux_len, aux_end, pos_aux)) = aux_info else {
            idx += 1;
            continue;
        };

        let after_idx = idx + aux_len;
        let Some(&(after_start, after_end, after_word)) = spans.get(after_idx) else {
            idx += 1;
            continue;
        };
        if !is_plain_spaces(para_text, aux_end, after_start) {
            idx += 1;
            continue;
        }
        let after_lower = normalize_word(after_word);

        if matches!(after_lower.as_str(), "hardly" | "scarcely" | "barely") {
            if !is_in_backticks_or_url(para_text, a_start, after_end) {
                let replacements = if matches!(a_lower.as_str(), "don't" | "do") {
                    vec![Replacement::new(match_initial_case(a_word, &after_lower))]
                } else if matches!(a_lower.as_str(), "doesn't" | "does" | "didn't" | "did") {
                    Vec::new()
                } else {
                    vec![Replacement::new(format!(
                        "{} {after_lower}",
                        match_initial_case(a_word, pos_aux)
                    ))]
                };
                out.push(RawFinding {
                    rule_id: "grammar.double_negative",
                    category: IssueCategory::SpellingAndGrammar,
                    severity,
                    confidence: Confidence::High,
                    rel_start: a_start,
                    rel_end: after_end,
                    title: "Double negative".to_owned(),
                    explanation: format!(
                        "`{after_word}` already carries negative meaning; avoid pairing it with a negative auxiliary."
                    ),
                    replacements,
                });
            }
            idx = after_idx + 1;
            continue;
        }

        if EN_NEG_TRANSITIVE_VERBS.contains(&after_lower.as_str())
            && let Some(&(obj_start, obj_end, obj_word)) = spans.get(after_idx + 1)
            && is_plain_spaces(para_text, after_end, obj_start)
            && !is_in_backticks_or_url(para_text, a_start, obj_end)
        {
            let obj_lower = normalize_word(obj_word);
            let neg_obj = match obj_lower.as_str() {
                "nothing" => Some((obj_end, "anything")),
                "nobody" => Some((obj_end, "anybody")),
                "nowhere" => Some((obj_end, "anywhere")),
                "no" => {
                    if let Some(&(next_s, next_e, next_w)) = spans.get(after_idx + 2)
                        && is_plain_spaces(para_text, obj_end, next_s)
                    {
                        let next_l = normalize_word(next_w);
                        if next_l == "one" {
                            Some((next_e, "anyone"))
                        } else if EN_NO_IDIOM_AFTER.contains(&next_l.as_str())
                            || (after_lower == "take" && next_l == "for")
                        {
                            None
                        } else if matches!(
                            after_lower.as_str(),
                            "have"
                                | "has"
                                | "had"
                                | "got"
                                | "get"
                                | "want"
                                | "need"
                                | "see"
                                | "find"
                                | "own"
                                | "owe"
                                | "know"
                                | "buy"
                                | "make"
                                | "give"
                                | "take"
                        ) {
                            Some((obj_end, "any"))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            };

            if let Some((span_end, replacement)) = neg_obj {
                out.push(RawFinding {
                    rule_id: "grammar.double_negative",
                    category: IssueCategory::SpellingAndGrammar,
                    severity,
                    confidence: Confidence::High,
                    rel_start: obj_start,
                    rel_end: span_end,
                    title: "Double negative".to_owned(),
                    explanation: format!(
                        "Avoid combining a negative verb with `{obj_word}` in standard prose; use `{replacement}`."
                    ),
                    replacements: vec![Replacement::new(match_initial_case(obj_word, replacement))],
                });
                idx = after_idx + 2;
                continue;
            }
        }
        idx += 1;
    }
}

fn check_en_missing_apostrophes(para_text: &str, out: &mut Vec<RawFinding>) {
    let spans = grammar_word_spans(para_text);
    for (idx, &(start, end, word)) in spans.iter().enumerate() {
        if is_in_backticks_or_url(para_text, start, end) {
            continue;
        }
        let lower = word.to_lowercase();
        let Some(&(_, fixed)) = EN_UNAMBIGUOUS_CONTRACTIONS
            .iter()
            .find(|&&(raw, _)| raw == lower)
        else {
            continue;
        };

        let all_upper = word.chars().all(char::is_uppercase);
        if matches!(lower.as_str(), "hes" | "shes") {
            if all_upper {
                continue;
            }
            if idx > 0
                && let Some(&(_, p_end, prev_word)) = spans.get(idx - 1)
                && is_plain_spaces(para_text, p_end, start)
                && matches!(
                    prev_word.to_lowercase().as_str(),
                    "the" | "two" | "three" | "many" | "all"
                )
            {
                continue;
            }
        }

        if lower == "wont" {
            if let Some(&(n_start, _, next_word)) = spans.get(idx + 1)
                && is_plain_spaces(para_text, end, n_start)
                && next_word.eq_ignore_ascii_case("to")
            {
                continue;
            }
            if idx > 0
                && let Some(&(_, p_end, prev_word)) = spans.get(idx - 1)
                && is_plain_spaces(para_text, p_end, start)
                && matches!(
                    prev_word.to_lowercase().as_str(),
                    "his" | "her" | "their" | "my" | "your" | "our" | "its" | "a" | "the" | "and"
                )
            {
                continue;
            }
        }

        if lower == "cant" {
            if let Some(&(n_start, _, next_word)) = spans.get(idx + 1)
                && is_plain_spaces(para_text, end, n_start)
                && next_word.eq_ignore_ascii_case("of")
            {
                continue;
            }
            if idx > 0
                && let Some(&(_, p_end, prev_word)) = spans.get(idx - 1)
                && is_plain_spaces(para_text, p_end, start)
                && matches!(
                    prev_word.to_lowercase().as_str(),
                    "the"
                        | "a"
                        | "an"
                        | "at"
                        | "of"
                        | "in"
                        | "religious"
                        | "political"
                        | "moral"
                        | "thieves"
                )
            {
                continue;
            }
        }

        let replacement = if all_upper {
            fixed.to_uppercase()
        } else {
            match_initial_case(word, fixed)
        };
        out.push(RawFinding {
            rule_id: "grammar.missing_apostrophe",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: start,
            rel_end: end,
            title: "Missing apostrophe in contraction".to_owned(),
            explanation: format!("Add the missing apostrophe in contraction `{replacement}`."),
            replacements: vec![Replacement::new(replacement)],
        });
    }
}

fn check_en_conjunctive_adverb_commas(para_text: &str, out: &mut Vec<RawFinding>) {
    let spans = word_spans(para_text);
    for idx in 0..spans.len().saturating_sub(2) {
        let Some(&(start, end, word)) = spans.get(idx) else {
            continue;
        };
        let Some(&(_, confidence)) = EN_SENTENCE_INITIAL_CONJUNCTIVE_ADVERBS
            .iter()
            .find(|&&(adv, _)| adv == word)
        else {
            continue;
        };
        if !is_sentence_start(para_text, start) || is_in_backticks_or_url(para_text, start, end) {
            continue;
        }
        let Some(&(next_start, _, next_word)) = spans.get(idx + 1) else {
            continue;
        };
        if !is_plain_spaces(para_text, end, next_start) {
            continue;
        }
        let next_lower = next_word.to_lowercase();
        if word == "However" {
            if EN_HOWEVER_DEGREE_OR_MANNER_NEXT.contains(&next_lower.as_str()) {
                continue;
            }
            if let Some(&(t_start, _, third_word)) = spans.get(idx + 2)
                && let Some(&(_, next_end, _)) = spans.get(idx + 1)
                && is_plain_spaces(para_text, next_end, t_start)
            {
                let third_lower = third_word.to_lowercase();
                if matches!(
                    (next_lower.as_str(), third_lower.as_str()),
                    ("you", "look" | "slice" | "put" | "view") | ("that" | "this" | "it", "may")
                ) {
                    continue;
                }
            }
        } else if EN_ADVERB_META_NEXT.contains(&next_lower.as_str()) {
            continue;
        }

        out.push(RawFinding {
            rule_id: "grammar.conjunctive_adverb_comma",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence,
            rel_start: start,
            rel_end: end,
            title: "Missing comma after introductory adverb".to_owned(),
            explanation: format!(
                "Place a comma after sentence-initial conjunctive adverb `{word}` (`{word},`)."
            ),
            replacements: vec![Replacement::new(format!("{word},"))],
        });
    }
}

fn map_unprotected_slice<'a>(
    para_text: &'a str,
    folded: &CaseFolded,
    lower_start: usize,
    lower_end: usize,
) -> Option<(usize, usize, &'a str)> {
    let (orig_start, orig_end, orig) = folded.map_slice(para_text, lower_start, lower_end)?;
    (!is_in_backticks_or_url(para_text, orig_start, orig_end))
        .then_some((orig_start, orig_end, orig))
}

fn map_unprotected_sub_slice<'a>(
    para_text: &'a str,
    folded: &CaseFolded,
    match_range: (usize, usize),
    target_range: (usize, usize),
) -> Option<(usize, usize, &'a str)> {
    let (m_start, m_end) = folded.map_range(para_text, match_range.0, match_range.1)?;
    if is_in_backticks_or_url(para_text, m_start, m_end) {
        return None;
    }
    folded.map_slice(para_text, target_range.0, target_range.1)
}

fn check_pt_mechanics(para_text: &str, folded: &CaseFolded, out: &mut Vec<RawFinding>) {
    let lower = folded.as_str();
    let mut cursor = 0usize;
    let nivel_needle = "a nível de";
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(nivel_needle)) {
        let start = cursor + rel;
        let end = start + nivel_needle.len();
        if is_word_boundary(lower, start, end)
            && let Some((orig_start, orig_end, orig)) =
                map_unprotected_slice(para_text, folded, start, end)
        {
            out.push(RawFinding {
                rule_id: "grammar.pt_crase",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: orig_start,
                rel_end: orig_end,
                title: "Uso da locução `a nível de`".to_owned(),
                explanation:
                    "Prefira `em nível de` ou `quanto a` em vez da locução `a nível de` na norma culta."
                        .to_owned(),
                replacements: vec![
                    Replacement::new(match_initial_case(orig, "em nível de")),
                    Replacement::new(match_initial_case(orig, "quanto a")),
                ],
            });
        }
        cursor = end;
    }

    let spans = word_spans(para_text);
    for (win_idx, win) in spans.windows(3).enumerate() {
        let [
            (p_start, p_end, prep),
            (m_start, m_end, pron),
            (v_start, v_end, verb),
        ] = *win
        else {
            continue;
        };
        if !(prep.eq_ignore_ascii_case("para") || prep.eq_ignore_ascii_case("pra"))
            || !pron.eq_ignore_ascii_case("mim")
        {
            continue;
        }
        if !is_plain_spaces(para_text, p_end, m_start)
            || !is_plain_spaces(para_text, m_end, v_start)
            || is_in_backticks_or_url(para_text, p_start, v_end)
        {
            continue;
        }
        let preceded_by_predicate = win_idx
            .checked_sub(1)
            .and_then(|prev_i| spans.get(prev_i))
            .filter(|&(_, prev_end, _)| is_plain_spaces(para_text, *prev_end, p_start))
            .is_some_and(|(_, _, prev_word)| {
                PT_PARA_MIM_PREDICATE_GUARDS.contains(&prev_word.to_lowercase().as_str())
            });
        if preceded_by_predicate {
            continue;
        }
        let verb_lower = verb.to_lowercase();
        if is_pt_infinitive(&verb_lower) {
            out.push(RawFinding {
                rule_id: "grammar.pt_pronoun_subject",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: m_start,
                rel_end: m_end,
                title: "Pronome sujeito antes de infinitivo".to_owned(),
                explanation: format!(
                    "Antes de verbo no infinitivo (`{verb}`), use o pronome reto `eu` (`{prep} eu {verb}`)."
                ),
                replacements: vec![Replacement::new(match_initial_case(pron, "eu"))],
            });
        }
    }

    for &(needle, target_sub, replacement, explanation) in PT_ONDE_AONDE_PATTERNS {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            if is_word_boundary(lower, start, end)
                && let Some(sub_rel) = needle.find(target_sub)
            {
                let t_start = start + sub_rel;
                let t_end = t_start + target_sub.len();
                if let Some((orig_start, orig_end, orig)) =
                    map_unprotected_sub_slice(para_text, folded, (start, end), (t_start, t_end))
                {
                    out.push(RawFinding {
                        rule_id: "grammar.pt_onde_aonde",
                        category: IssueCategory::SpellingAndGrammar,
                        severity: Severity::Warning,
                        confidence: Confidence::High,
                        rel_start: orig_start,
                        rel_end: orig_end,
                        title: "Uso de `onde` / `aonde`".to_owned(),
                        explanation: explanation.to_owned(),
                        replacements: vec![Replacement::new(match_initial_case(orig, replacement))],
                    });
                }
            }
            cursor = end;
        }
    }

    for win in spans.windows(2) {
        let [(m_start, m_end, adv), (a_start, a_end, adj)] = *win else {
            continue;
        };
        if !adv.eq_ignore_ascii_case("meia")
            || !is_plain_spaces(para_text, m_end, a_start)
            || is_in_backticks_or_url(para_text, m_start, a_end)
        {
            continue;
        }
        if PT_MEIA_ADVERBIO_ADJS.contains(&adj.to_lowercase().as_str()) {
            out.push(RawFinding {
                rule_id: "grammar.pt_adverb_agreement",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: m_start,
                rel_end: m_end,
                title: "Advérbio `meio` invariável".to_owned(),
                explanation: format!(
                    "Com sentido de \"um pouco\" antes de adjetivo (`{adj}`), o advérbio `meio` é invariável."
                ),
                replacements: vec![Replacement::new(match_initial_case(adv, "meio"))],
            });
        }
    }

    for &(start, end, word) in &spans {
        if word.eq_ignore_ascii_case("menas") && !is_in_backticks_or_url(para_text, start, end) {
            out.push(RawFinding {
                rule_id: "grammar.pt_adverb_agreement",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: start,
                rel_end: end,
                title: "Forma invariável `menos`".to_owned(),
                explanation: "A palavra `menos` é invariável; não existe a forma `menas`."
                    .to_owned(),
                replacements: vec![Replacement::new(match_initial_case(word, "menos"))],
            });
        }
    }

    for &(needle, target_sub, replacement) in PT_IMPERSONAL_HAVER_AUX {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            if is_word_boundary(lower, start, end)
                && let Some(sub_rel) = needle.find(target_sub)
            {
                let t_start = start + sub_rel;
                let t_end = t_start + target_sub.len();
                if let Some((orig_start, orig_end, orig)) =
                    map_unprotected_sub_slice(para_text, folded, (start, end), (t_start, t_end))
                {
                    out.push(RawFinding {
                        rule_id: "grammar.pt_existential",
                        category: IssueCategory::SpellingAndGrammar,
                        severity: Severity::Warning,
                        confidence: Confidence::High,
                        rel_start: orig_start,
                        rel_end: orig_end,
                        title: "Verbo impessoal `haver`".to_owned(),
                        explanation: format!(
                            "Na locução com `haver` impessoal, o verbo auxiliar também permanece no singular (`{replacement} haver`)."
                        ),
                        replacements: vec![Replacement::new(match_initial_case(orig, replacement))],
                    });
                }
            }
            cursor = end;
        }
    }
}

fn is_pt_infinitive(lower: &str) -> bool {
    if PT_NON_INFINITIVE_WORDS.contains(&lower) {
        return false;
    }
    if PT_POR_INFINITIVES.contains(&lower) || PT_SHORT_INFINITIVES.contains(&lower) {
        return true;
    }
    lower.chars().count() >= 4
        && (lower.ends_with("ar") || lower.ends_with("er") || lower.ends_with("ir"))
}

fn check_es_mechanics(para_text: &str, folded: &CaseFolded, out: &mut Vec<RawFinding>) {
    let lower = folded.as_str();
    let mut cursor = 0usize;
    let nivel_needle = "a nivel de";
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(nivel_needle)) {
        let start = cursor + rel;
        let end = start + nivel_needle.len();
        let next_word = lower
            .get(end..)
            .and_then(|rest| rest.split_whitespace().next())
            .map(|w| w.trim_end_matches(|c: char| !c.is_alphabetic()))
            .unwrap_or("");
        if is_word_boundary(lower, start, end)
            && !next_word.is_empty()
            && !ES_A_NIVEL_DE_PHYSICAL.contains(&next_word)
            && let Some((orig_start, orig_end, orig)) =
                map_unprotected_slice(para_text, folded, start, end)
        {
            out.push(RawFinding {
                rule_id: "grammar.es_preposition_phrase",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: orig_start,
                rel_end: orig_end,
                title: "Locución `a nivel de`".to_owned(),
                explanation:
                    "Evite `a nivel de` fuera de contextos físicos de altura; use `en cuanto a`, `respecto a` o `en el nivel de`."
                        .to_owned(),
                replacements: vec![
                    Replacement::new(match_initial_case(orig, "en cuanto a")),
                    Replacement::new(match_initial_case(orig, "respecto a")),
                    Replacement::new(match_initial_case(orig, "en el nivel de")),
                ],
            });
        }
        cursor = end;
    }

    let mut cursor = 0usize;
    let en_base_needle = "en base a";
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(en_base_needle)) {
        let start = cursor + rel;
        let end = start + en_base_needle.len();
        let next_word = lower
            .get(end..)
            .and_then(|rest| rest.split_whitespace().next())
            .map(|w| w.trim_end_matches(|c: char| !c.is_alphabetic()))
            .unwrap_or("");
        let has_following_object =
            next_word.chars().count() >= 2 && next_word.chars().all(char::is_alphabetic);
        if is_word_boundary(lower, start, end)
            && has_following_object
            && let Some((orig_start, orig_end, orig)) =
                map_unprotected_slice(para_text, folded, start, end)
        {
            out.push(RawFinding {
                rule_id: "grammar.es_preposition_phrase",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: orig_start,
                rel_end: orig_end,
                title: "Locución `en base a`".to_owned(),
                explanation: "En español culto se prefiere `con base en` en lugar de `en base a`."
                    .to_owned(),
                replacements: vec![Replacement::new(match_initial_case(orig, "con base en"))],
            });
        }
        cursor = end;
    }

    let mut cursor = 0usize;
    let grosso_needle = "a grosso modo";
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(grosso_needle)) {
        let start = cursor + rel;
        let end = start + grosso_needle.len();
        if is_word_boundary(lower, start, end)
            && let Some((orig_start, orig_end, orig)) =
                map_unprotected_slice(para_text, folded, start, end)
        {
            out.push(RawFinding {
                rule_id: "grammar.es_preposition_phrase",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: orig_start,
                rel_end: orig_end,
                title: "Locución `grosso modo`".to_owned(),
                explanation: "La locución latina `grosso modo` se emplea sin la preposición `a`."
                    .to_owned(),
                replacements: vec![Replacement::new(match_initial_case(orig, "grosso modo"))],
            });
        }
        cursor = end;
    }

    for &(needle, replacement) in ES_CONTRA_CORRELATIVES {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            if is_word_boundary(lower, start, end)
                && let Some((orig_start, orig_end, orig)) =
                    map_unprotected_slice(para_text, folded, start, end)
            {
                out.push(RawFinding {
                    rule_id: "grammar.es_correlative",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: orig_start,
                    rel_end: orig_end,
                    title: "Correlación `cuanto más`".to_owned(),
                    explanation: format!(
                        "En construcciones correlativas use `{replacement}` en lugar de `{needle}`."
                    ),
                    replacements: vec![Replacement::new(match_initial_case(orig, replacement))],
                });
            }
            cursor = end;
        }
    }

    for &(needle, replacement) in ES_POSSESSIVE_ADVERB_RULES {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            if is_word_boundary(lower, start, end)
                && let Some((orig_start, orig_end, orig)) =
                    map_unprotected_slice(para_text, folded, start, end)
            {
                out.push(RawFinding {
                    rule_id: "grammar.es_possessive_adverb",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: orig_start,
                    rel_end: orig_end,
                    title: "Adverbio con posesivo".to_owned(),
                    explanation: format!(
                        "Con adverbios de lugar use la preposición `de` + pronombre (`{replacement}`)."
                    ),
                    replacements: vec![Replacement::new(match_initial_case(orig, replacement))],
                });
            }
            cursor = end;
        }
    }

    for &(needle, target_sub, replacement) in ES_IMPERSONAL_HABER_AUX {
        let mut cursor = 0usize;
        while let Some(rel) = lower.get(cursor..).and_then(|s| s.find(needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            let next_word = lower
                .get(end..)
                .and_then(|rest| rest.split_whitespace().next())
                .map(|w| w.trim_end_matches(|c: char| !c.is_alphabetic()))
                .unwrap_or("");
            let looks_participle = next_word.ends_with("ado")
                || next_word.ends_with("ido")
                || matches!(
                    next_word,
                    "hecho"
                        | "visto"
                        | "escrito"
                        | "dicho"
                        | "puesto"
                        | "abierto"
                        | "cubierto"
                        | "roto"
                        | "vuelto"
                        | "resuelto"
                        | "muerto"
                );
            if is_word_boundary(lower, start, end)
                && !looks_participle
                && let Some(sub_rel) = needle.find(target_sub)
            {
                let t_start = start + sub_rel;
                let t_end = t_start + target_sub.len();
                if let Some((orig_start, orig_end, orig)) =
                    map_unprotected_sub_slice(para_text, folded, (start, end), (t_start, t_end))
                {
                    out.push(RawFinding {
                        rule_id: "grammar.es_existential",
                        category: IssueCategory::SpellingAndGrammar,
                        severity: Severity::Warning,
                        confidence: Confidence::High,
                        rel_start: orig_start,
                        rel_end: orig_end,
                        title: "Uso impersonal de `haber`".to_owned(),
                        explanation: format!(
                            "Con `haber` existencial impersonal, el auxiliar también va en singular (`{replacement}`)."
                        ),
                        replacements: vec![Replacement::new(match_initial_case(orig, replacement))],
                    });
                }
            }
            cursor = end;
        }
    }
}

fn is_sentence_start(text: &str, start: usize) -> bool {
    let Some(before) = text.get(..start) else {
        return false;
    };
    let trimmed = before.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '“' | '\'' | '‘' | '(' | '[')
    });
    if trimmed.is_empty() {
        return true;
    }
    let Some(last) = trimmed.chars().next_back() else {
        return true;
    };
    if matches!(last, '!' | '?') {
        return true;
    }
    if last == '.' {
        let before_dot = trimmed.trim_end_matches('.');
        let prev_word = before_dot
            .rsplit(|c: char| !c.is_alphabetic())
            .next()
            .unwrap_or("")
            .to_lowercase();
        return prev_word.chars().count() > 1 && !EN_ABBREV_PREFIXES.contains(&prev_word.as_str());
    }
    false
}

fn is_plain_spaces(text: &str, left_end: usize, right_start: usize) -> bool {
    text.get(left_end..right_start)
        .is_some_and(|gap| !gap.is_empty() && gap.chars().all(|c| c == ' '))
}

fn is_in_backticks_or_url(text: &str, start: usize, end: usize) -> bool {
    let Some(before) = text.get(..start) else {
        return false;
    };
    if before.chars().filter(|&c| c == '`').count() % 2 == 1 {
        return true;
    }
    if text.get(start..end).is_some_and(|s| s.contains('`')) {
        return true;
    }
    let tok_start = before
        .char_indices()
        .rev()
        .find(|&(_, c)| c.is_whitespace())
        .map_or(0, |(idx, c)| idx + c.len_utf8());
    let tok_end = text
        .get(start..)
        .and_then(|s| s.find(char::is_whitespace))
        .map_or(text.len(), |rel| start + rel);
    let token = text.get(tok_start..tok_end).unwrap_or("");
    token.contains("://") || token.starts_with("www.")
}

fn normalize_word(word: &str) -> String {
    word.replace('’', "'").to_lowercase()
}

fn grammar_word_spans(text: &str) -> Vec<(usize, usize, &str)> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        let is_word = ch.is_alphanumeric() || matches!(ch, '-' | '\'' | '’');
        match (start, is_word) {
            (None, true) => start = Some(idx),
            (Some(s), false) => {
                push_trimmed_grammar_word(text, s, idx, &mut spans);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        push_trimmed_grammar_word(text, s, text.len(), &mut spans);
    }
    spans
}

fn push_trimmed_grammar_word<'a>(
    text: &'a str,
    raw_start: usize,
    raw_end: usize,
    out: &mut Vec<(usize, usize, &'a str)>,
) {
    let Some(slice) = text.get(raw_start..raw_end) else {
        return;
    };
    let trimmed_start = slice.trim_start_matches(['-', '\'', '’']);
    let lead = slice.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end_matches(['-', '\'', '’']);
    if trimmed.is_empty() || !trimmed.chars().any(char::is_alphabetic) {
        return;
    }
    let start = raw_start + lead;
    let end = start + trimmed.len();
    out.push((start, end, trimmed));
}

fn raw_space_tokens(text: &str) -> Vec<(usize, usize, &str)> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(s) = start.take()
                && let Some(slice) = text.get(s..idx)
            {
                tokens.push((s, idx, slice));
            }
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start
        && let Some(slice) = text.get(s..)
    {
        tokens.push((s, text.len(), slice));
    }
    tokens
}
