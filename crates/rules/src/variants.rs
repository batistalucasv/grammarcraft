use craft_proof::ProofLang;
use grammarcraft_core::{
    Confidence, Context, Formality, IssueCategory, Replacement, Severity, WritingGoals,
};

use crate::RawFinding;
use crate::clarity::word_spans;

const EN_US_GB_PAIRS: &[(&str, &str)] = &[
    ("color", "colour"),
    ("colors", "colours"),
    ("colored", "coloured"),
    ("coloring", "colouring"),
    ("favor", "favour"),
    ("favorite", "favourite"),
    ("favorites", "favourites"),
    ("honor", "honour"),
    ("honors", "honours"),
    ("honored", "honoured"),
    ("humor", "humour"),
    ("labor", "labour"),
    ("neighbor", "neighbour"),
    ("neighbors", "neighbours"),
    ("neighborhood", "neighbourhood"),
    ("behavior", "behaviour"),
    ("behaviors", "behaviours"),
    ("behavioral", "behavioural"),
    ("center", "centre"),
    ("centers", "centres"),
    ("centered", "centred"),
    ("meter", "metre"),
    ("meters", "metres"),
    ("kilometer", "kilometre"),
    ("kilometers", "kilometres"),
    ("liter", "litre"),
    ("liters", "litres"),
    ("fiber", "fibre"),
    ("fibers", "fibres"),
    ("theater", "theatre"),
    ("theaters", "theatres"),
    ("defense", "defence"),
    ("defenses", "defences"),
    ("offense", "offence"),
    ("offenses", "offences"),
    ("program", "programme"),
    ("programs", "programmes"),
    ("analyze", "analyse"),
    ("analyzed", "analysed"),
    ("analyzing", "analysing"),
    ("organize", "organise"),
    ("organizes", "organises"),
    ("organized", "organised"),
    ("organizing", "organising"),
    ("organization", "organisation"),
    ("organizations", "organisations"),
    ("realize", "realise"),
    ("realizes", "realises"),
    ("realized", "realised"),
    ("realizing", "realising"),
    ("recognize", "recognise"),
    ("recognizes", "recognises"),
    ("recognized", "recognised"),
    ("recognizing", "recognising"),
    ("apologize", "apologise"),
    ("apologizes", "apologises"),
    ("apologized", "apologised"),
    ("emphasize", "emphasise"),
    ("emphasized", "emphasised"),
    ("prioritize", "prioritise"),
    ("prioritized", "prioritised"),
    ("summarize", "summarise"),
    ("summarized", "summarised"),
    ("catalog", "catalogue"),
    ("catalogs", "catalogues"),
    ("cataloged", "catalogued"),
    ("dialog", "dialogue"),
    ("dialogs", "dialogues"),
    ("analog", "analogue"),
    ("canceled", "cancelled"),
    ("canceling", "cancelling"),
    ("traveling", "travelling"),
    ("traveled", "travelled"),
    ("traveler", "traveller"),
    ("travelers", "travellers"),
    ("labeled", "labelled"),
    ("labeling", "labelling"),
    ("modeled", "modelled"),
    ("modeling", "modelling"),
    ("gray", "grey"),
    ("grayer", "greyer"),
    ("grayest", "greyest"),
    ("jewelry", "jewellery"),
    ("maneuver", "manoeuvre"),
    ("pediatric", "paediatric"),
    ("anemia", "anaemia"),
    ("diarrhea", "diarrhoea"),
    ("fulfill", "fulfil"),
    ("skillful", "skilful"),
    ("enroll", "enrol"),
    ("enrollment", "enrolment"),
    ("checkbook", "chequebook"),
    ("pajamas", "pyjamas"),
    ("artifact", "artefact"),
    ("skeptic", "sceptic"),
    ("skeptical", "sceptical"),
    ("plow", "plough"),
    ("mold", "mould"),
    ("smolder", "smoulder"),
];

const PT_BR_PT_PAIRS: &[(&str, &str)] = &[
    ("fato", "facto"),
    ("fatos", "factos"),
    ("ótimo", "óptimo"),
    ("ótima", "óptima"),
    ("ótimos", "óptimos"),
    ("ótimas", "óptimas"),
    ("ação", "acção"),
    ("ações", "acções"),
    ("direto", "directo"),
    ("direta", "directa"),
    ("diretos", "directos"),
    ("diretas", "directas"),
    ("diretamente", "directamente"),
    ("projeto", "projecto"),
    ("projetos", "projectos"),
    ("recepção", "receção"),
    ("adoção", "adopção"),
    ("atual", "actual"),
    ("atuais", "actuais"),
    ("atualmente", "actualmente"),
    ("objetivo", "objectivo"),
    ("objetivos", "objectivos"),
    ("contato", "contacto"),
    ("contatos", "contactos"),
    ("direção", "direcção"),
    ("direções", "direcções"),
    ("seleção", "selecção"),
    ("seleções", "selecções"),
    ("coleção", "colecção"),
    ("coleções", "colecções"),
    ("proteção", "protecção"),
    ("correção", "correcção"),
    ("exato", "exacto"),
    ("exata", "exacta"),
    ("exatamente", "exactamente"),
    ("setor", "sector"),
    ("setores", "sectores"),
    ("ativo", "activo"),
    ("ativa", "activa"),
    ("ativos", "activos"),
    ("ativas", "activas"),
    ("efetivo", "efectivo"),
    ("efetiva", "efectiva"),
    ("equipe", "equipa"),
    ("equipes", "equipas"),
    ("usuário", "utilizador"),
    ("usuária", "utilizadora"),
    ("usuários", "utilizadores"),
    ("arquivo", "ficheiro"),
    ("arquivos", "ficheiros"),
    ("registro", "registo"),
    ("registros", "registos"),
    ("planejamento", "planeamento"),
    ("trem", "comboio"),
    ("trens", "comboios"),
    ("ônibus", "autocarro"),
    ("caminhão", "camião"),
    ("caminhões", "camiões"),
    ("geladeira", "frigorífico"),
    ("xícara", "chávena"),
    ("xícaras", "chávenas"),
];

pub(crate) fn check_paragraph(
    para_text: &str,
    lang: ProofLang,
    goals: WritingGoals,
) -> Vec<RawFinding> {
    let severity = if goals.context == Context::Creative && goals.formality == Formality::Informal {
        Severity::Suggestion
    } else {
        Severity::Warning
    };
    let mut out = Vec::new();
    match lang {
        ProofLang::En => {
            scan_pairs(
                para_text,
                EN_US_GB_PAIRS,
                false,
                "variants.en_us",
                "en-US",
                severity,
                &mut out,
            );
        }
        ProofLang::EnGb | ProofLang::EnAu | ProofLang::EnCa => {
            scan_pairs(
                para_text,
                EN_US_GB_PAIRS,
                true,
                "variants.en_gb",
                "en-GB",
                severity,
                &mut out,
            );
        }
        ProofLang::Pt => {
            scan_pairs(
                para_text,
                PT_BR_PT_PAIRS,
                false,
                "variants.pt_br",
                "pt-BR",
                severity,
                &mut out,
            );
        }
        ProofLang::Pack(locale) if locale.as_str() == "pt-pt" => {
            scan_pairs(
                para_text,
                PT_BR_PT_PAIRS,
                true,
                "variants.pt_pt",
                "pt-PT",
                severity,
                &mut out,
            );
        }
        _ => {}
    }
    out
}

fn scan_pairs(
    para_text: &str,
    pairs: &[(&str, &str)],
    expect_first_as_wrong: bool,
    rule_id: &'static str,
    target_tag: &str,
    severity: Severity,
    out: &mut Vec<RawFinding>,
) {
    for (start, end, word) in word_spans(para_text) {
        let lower = word.to_lowercase();
        let matched = pairs.iter().find_map(|&(preferred_a, preferred_b)| {
            if expect_first_as_wrong && lower == preferred_a {
                Some(preferred_b)
            } else if !expect_first_as_wrong && lower == preferred_b {
                Some(preferred_a)
            } else {
                None
            }
        });
        let Some(target_word) = matched else {
            continue;
        };
        let suggested = preserve_case(word, target_word);
        let is_pt = target_tag.starts_with("pt");
        let title = if is_pt {
            "Consistência regional".to_owned()
        } else {
            "Regional spelling consistency".to_owned()
        };
        let explanation = if is_pt {
            format!(
                "Grafia de outra variante regional para `{target_tag}`; considere `{suggested}`."
            )
        } else {
            format!("Mixed regional spelling for `{target_tag}`; consider `{suggested}`.")
        };
        out.push(RawFinding {
            rule_id,
            category: IssueCategory::SpellingAndGrammar,
            severity,
            confidence: Confidence::High,
            rel_start: start,
            rel_end: end,
            title,
            explanation,
            replacements: vec![Replacement::new(suggested)],
        });
    }
}

fn preserve_case(original: &str, target: &str) -> String {
    if original.chars().count() > 1 && original.chars().all(|c| !c.is_lowercase()) {
        return target.to_uppercase();
    }
    if original.chars().next().is_some_and(char::is_uppercase) {
        let mut chars = target.chars();
        return match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => String::new(),
        };
    }
    target.to_owned()
}
