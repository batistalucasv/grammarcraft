#![forbid(unsafe_code)]

//! Ultra-fast, high-precision deterministic PT-BR checks for everyday writing:
//!
//! - **Part A:** Unambiguous PT-BR accentuation table (~220 common Portuguese words
//!   that do not exist as valid unaccented words in Portuguese).
//! - **Part B:** Everyday PT-BR verbal/colloquial agreement, pronoun, existential,
//!   and spelling/spacing traps with strict anti-false-positive guards.

use grammarcraft_core::{Confidence, IssueCategory, Replacement, Severity};

use crate::RawFinding;

/// Sorted `(unaccented_lowercase, accented_lowercase)` table of unambiguous PT-BR
/// words that have NO valid unaccented homograph (verb, noun, or function word).
///
/// Explicitly excluded homographs (never add here): `e`, `a`, `o`, `as`, `os`,
/// `esta`, `este`, `nos`, `pais`, `sabia`, `secretaria`, `seria`, `media`,
/// `duvida`, `divida`, `pratica`, `publica`, `publico`, `numero`, `calculo`,
/// `analise`, `critica`, `fabrica`, `musica`, `inicio`, `negocio`, `beneficio`,
/// `referencia`, `experiencia`, `sequencia`, `evidencia`, `agencia`, `forca`,
/// `trafego`, `transito`, `credito`, `debito`, `habito`, `diagnostico`,
/// `especifico`, `especifica`, `voluntario`, `conferencia`.
const PT_BR_UNAMBIGUOUS_ACCENTS: &[(&str, &str)] = &[
    ("acao", "ação"),
    ("acessivel", "acessível"),
    ("acoes", "ações"),
    ("agradavel", "agradável"),
    ("alem", "além"),
    ("alguem", "alguém"),
    ("alteracao", "alteração"),
    ("alteracoes", "alterações"),
    ("amanha", "amanhã"),
    ("ambito", "âmbito"),
    ("amigavel", "amigável"),
    ("aniversario", "aniversário"),
    ("aplicacao", "aplicação"),
    ("aplicacoes", "aplicações"),
    ("apos", "após"),
    ("apresentacao", "apresentação"),
    ("assistencia", "assistência"),
    ("atencao", "atenção"),
    ("atras", "atrás"),
    ("atraves", "através"),
    ("atualizacao", "atualização"),
    ("atualizacoes", "atualizações"),
    ("audiencia", "audiência"),
    ("ausencia", "ausência"),
    ("autenticacao", "autenticação"),
    ("automatica", "automática"),
    ("automatico", "automático"),
    ("autorizacao", "autorização"),
    ("avaliacao", "avaliação"),
    ("avaliacoes", "avaliações"),
    ("basica", "básica"),
    ("basico", "básico"),
    ("bencao", "bênção"),
    ("beneficios", "benefícios"),
    ("botao", "botão"),
    ("botoes", "botões"),
    ("calculos", "cálculos"),
    ("calendario", "calendário"),
    ("capitulos", "capítulos"),
    ("cartao", "cartão"),
    ("cartoes", "cartões"),
    ("cenario", "cenário"),
    ("cidadao", "cidadão"),
    ("cidadaos", "cidadãos"),
    ("ciencia", "ciência"),
    ("classica", "clássica"),
    ("classico", "clássico"),
    ("cobranca", "cobrança"),
    ("codigo", "código"),
    ("codigos", "códigos"),
    ("coerencia", "coerência"),
    ("comentario", "comentário"),
    ("comentarios", "comentários"),
    ("compativel", "compatível"),
    ("competencia", "competência"),
    ("comunicacao", "comunicação"),
    ("conclusao", "conclusão"),
    ("condicao", "condição"),
    ("condicoes", "condições"),
    ("conexao", "conexão"),
    ("confianca", "confiança"),
    ("confiavel", "confiável"),
    ("configuracao", "configuração"),
    ("configuracoes", "configurações"),
    ("confirmacao", "confirmação"),
    ("confortavel", "confortável"),
    ("confusao", "confusão"),
    ("consciencia", "consciência"),
    ("consequencia", "consequência"),
    ("consistencia", "consistência"),
    ("conteudo", "conteúdo"),
    ("conteudos", "conteúdos"),
    ("contribuicao", "contribuição"),
    ("conveniencia", "conveniência"),
    ("coracao", "coração"),
    ("correcao", "correção"),
    ("correspondencia", "correspondência"),
    ("criacao", "criação"),
    ("crianca", "criança"),
    ("criterio", "critério"),
    ("criterios", "critérios"),
    ("decisao", "decisão"),
    ("decisoes", "decisões"),
    ("definicao", "definição"),
    ("dependencia", "dependência"),
    ("descricao", "descrição"),
    ("destinatario", "destinatário"),
    ("diagnosticos", "diagnósticos"),
    ("dicionario", "dicionário"),
    ("diferenca", "diferença"),
    ("diferencas", "diferenças"),
    ("dificil", "difícil"),
    ("direcao", "direção"),
    ("discussao", "discussão"),
    ("disponivel", "disponível"),
    ("distribuicao", "distribuição"),
    ("documentacao", "documentação"),
    ("doenca", "doença"),
    ("economica", "econômica"),
    ("economico", "econômico"),
    ("educacao", "educação"),
    ("eficiencia", "eficiência"),
    ("eletronica", "eletrônica"),
    ("eletronico", "eletrônico"),
    ("emergencia", "emergência"),
    ("enfase", "ênfase"),
    ("entao", "então"),
    ("escritorio", "escritório"),
    ("especificos", "específicos"),
    ("esperanca", "esperança"),
    ("espetaculo", "espetáculo"),
    ("estacao", "estação"),
    ("estao", "estão"),
    ("estatistica", "estatística"),
    ("estavel", "estável"),
    ("estrategia", "estratégia"),
    ("evolucao", "evolução"),
    ("excecao", "exceção"),
    ("excelencia", "excelência"),
    ("exclusao", "exclusão"),
    ("execucao", "execução"),
    ("exercicio", "exercício"),
    ("exigencia", "exigência"),
    ("existencia", "existência"),
    ("exito", "êxito"),
    ("explicacao", "explicação"),
    ("extensao", "extensão"),
    ("facil", "fácil"),
    ("familia", "família"),
    ("favoravel", "favorável"),
    ("flexivel", "flexível"),
    ("formulario", "formulário"),
    ("frequencia", "frequência"),
    ("funcao", "função"),
    ("funcoes", "funções"),
    ("gestao", "gestão"),
    ("grafico", "gráfico"),
    ("hipotese", "hipótese"),
    ("historia", "história"),
    ("horario", "horário"),
    ("horarios", "horários"),
    ("imovel", "imóvel"),
    ("impossivel", "impossível"),
    ("inclusao", "inclusão"),
    ("independencia", "independência"),
    ("indice", "índice"),
    ("indispensavel", "indispensável"),
    ("informacao", "informação"),
    ("informacoes", "informações"),
    ("instalacao", "instalação"),
    ("instituicao", "instituição"),
    ("integracao", "integração"),
    ("inteligencia", "inteligência"),
    ("intencao", "intenção"),
    ("inutil", "inútil"),
    ("irmao", "irmão"),
    ("irmaos", "irmãos"),
    ("itinerario", "itinerário"),
    ("licenca", "licença"),
    ("logica", "lógica"),
    ("logico", "lógico"),
    ("manutencao", "manutenção"),
    ("materia", "matéria"),
    ("maxima", "máxima"),
    ("maximo", "máximo"),
    ("memoria", "memória"),
    ("merito", "mérito"),
    ("minima", "mínima"),
    ("minimo", "mínimo"),
    ("ministerio", "ministério"),
    ("modulos", "módulos"),
    ("movel", "móvel"),
    ("mudanca", "mudança"),
    ("mudancas", "mudanças"),
    ("nacao", "nação"),
    ("nao", "não"),
    ("necessaria", "necessária"),
    ("necessario", "necessário"),
    ("negocios", "negócios"),
    ("ninguem", "ninguém"),
    ("nivel", "nível"),
    ("notificacao", "notificação"),
    ("numeros", "números"),
    ("obstaculo", "obstáculo"),
    ("obvia", "óbvia"),
    ("obvio", "óbvio"),
    ("ocorrencia", "ocorrência"),
    ("opcao", "opção"),
    ("opcoes", "opções"),
    ("operacao", "operação"),
    ("opiniao", "opinião"),
    ("organizacao", "organização"),
    ("orgao", "órgão"),
    ("orgaos", "órgãos"),
    ("otima", "ótima"),
    ("otimo", "ótimo"),
    ("paciencia", "paciência"),
    ("padrao", "padrão"),
    ("padroes", "padrões"),
    ("parabens", "parabéns"),
    ("periodo", "período"),
    ("permissao", "permissão"),
    ("pessima", "péssima"),
    ("pessimo", "péssimo"),
    ("politica", "política"),
    ("politico", "político"),
    ("porem", "porém"),
    ("possivel", "possível"),
    ("preferencia", "preferência"),
    ("prejuizo", "prejuízo"),
    ("presenca", "presença"),
    ("previa", "prévia"),
    ("previo", "prévio"),
    ("previsao", "previsão"),
    ("producao", "produção"),
    ("propria", "própria"),
    ("proprio", "próprio"),
    ("provavel", "provável"),
    ("proxima", "próxima"),
    ("proximo", "próximo"),
    ("publicacao", "publicação"),
    ("publicos", "públicos"),
    ("questao", "questão"),
    ("questoes", "questões"),
    ("rapida", "rápida"),
    ("rapido", "rápido"),
    ("razao", "razão"),
    ("razoavel", "razoável"),
    ("recomendacao", "recomendação"),
    ("regiao", "região"),
    ("relacao", "relação"),
    ("relatorio", "relatório"),
    ("relatorios", "relatórios"),
    ("resistencia", "resistência"),
    ("responsavel", "responsável"),
    ("reuniao", "reunião"),
    ("reunioes", "reuniões"),
    ("revisao", "revisão"),
    ("sabado", "sábado"),
    ("salario", "salário"),
    ("saudavel", "saudável"),
    ("saude", "saúde"),
    ("secao", "seção"),
    ("seguranca", "segurança"),
    ("servico", "serviço"),
    ("servicos", "serviços"),
    ("sessao", "sessão"),
    ("sintese", "síntese"),
    ("situacao", "situação"),
    ("solicitacao", "solicitação"),
    ("solucao", "solução"),
    ("solucoes", "soluções"),
    ("substituicao", "substituição"),
    ("sugestao", "sugestão"),
    ("tambem", "também"),
    ("tecnica", "técnica"),
    ("tecnico", "técnico"),
    ("tendencia", "tendência"),
    ("terca", "terça"),
    ("titulo", "título"),
    ("titulos", "títulos"),
    ("traducao", "tradução"),
    ("transacao", "transação"),
    ("transferencia", "transferência"),
    ("transparencia", "transparência"),
    ("ultimos", "últimos"),
    ("unica", "única"),
    ("unico", "único"),
    ("urgencia", "urgência"),
    ("usuario", "usuário"),
    ("usuarios", "usuários"),
    ("util", "útil"),
    ("validacao", "validação"),
    ("veiculos", "veículos"),
    ("verificacao", "verificação"),
    ("versao", "versão"),
    ("versoes", "versões"),
    ("vitoria", "vitória"),
    ("voce", "você"),
    ("voces", "vocês"),
];

/// Sorted single-word spelling/spacing traps in everyday PT-BR.
const PT_BR_SINGLE_WORD_TRAPS: &[(&str, &str, &str)] = &[
    ("apartir", "a partir", "Escreva separadamente: `a partir`."),
    (
        "atoa",
        "à toa",
        "Escreva separadamente e com crase: `à toa`.",
    ),
    (
        "atravez",
        "através",
        "A grafia correta é `através` (com `s`).",
    ),
    (
        "beneficiente",
        "beneficente",
        "A grafia correta é `beneficente` (sem `i` antes de `ente`).",
    ),
    (
        "concerteza",
        "com certeza",
        "Escreva separadamente: `com certeza`.",
    ),
    ("denovo", "de novo", "Escreva separadamente: `de novo`."),
    (
        "derepente",
        "de repente",
        "Escreva separadamente: `de repente`.",
    ),
    (
        "derrepente",
        "de repente",
        "Escreva separadamente e com um só `r`: `de repente`.",
    ),
    (
        "esteje",
        "esteja",
        "A forma padrão do presente do subjuntivo de `estar` é `esteja`.",
    ),
    (
        "excessao",
        "exceção",
        "A grafia correta é `exceção` (com `ç`).",
    ),
    (
        "excessão",
        "exceção",
        "A grafia correta é `exceção` (com `ç`).",
    ),
    (
        "fuciona",
        "funciona",
        "A grafia correta é `funciona` (com `n`).",
    ),
    (
        "menas",
        "menos",
        "A palavra `menos` é invariável; não existe a forma `menas`.",
    ),
    (
        "porfavor",
        "por favor",
        "Escreva separadamente: `por favor`.",
    ),
    ("porisso", "por isso", "Escreva separadamente: `por isso`."),
    (
        "previlegio",
        "privilégio",
        "A grafia correta é `privilégio` (com `i`).",
    ),
    (
        "previlégio",
        "privilégio",
        "A grafia correta é `privilégio` (com `i`).",
    ),
    (
        "rescrito",
        "reescrito",
        "A grafia correta é `reescrito` (com dois `e`s).",
    ),
    (
        "seje",
        "seja",
        "A forma padrão do presente do subjuntivo de `ser` é `seja`.",
    ),
];

const NOS_VERB_FIXES: &[(&str, &str)] = &[
    ("vai", "vamos"),
    ("foi", "fomos"),
    ("fez", "fizemos"),
    ("tem", "temos"),
    ("está", "estamos"),
    ("pode", "podemos"),
    ("precisa", "precisamos"),
    ("quer", "queremos"),
    ("é", "somos"),
    ("era", "éramos"),
];

const A_GENTE_VERB_FIXES: &[(&str, &str)] = &[
    ("vamos", "vai"),
    ("fomos", "foi"),
    ("fizemos", "fez"),
    ("estamos", "está"),
    ("estávamos", "estava"),
    ("estavamos", "estava"),
    ("temos", "tem"),
    ("tínhamos", "tinha"),
    ("tinhamos", "tinha"),
    ("podemos", "pode"),
    ("precisamos", "precisa"),
    ("queremos", "quer"),
    ("sabemos", "sabe"),
    ("devemos", "deve"),
    ("conseguimos", "consegue"),
    ("somos", "é"),
];

const EU_VERB_FIXES: &[(&str, &str)] = &[
    ("precisa", "preciso"),
    ("vai", "vou"),
    ("fez", "fiz"),
    ("está", "estou"),
    ("tem", "tenho"),
    ("pode", "posso"),
    ("quer", "quero"),
    ("foi", "fui"),
];

const VOCE_VERB_FIXES: &[(&str, &str)] = &[
    ("podem", "pode"),
    ("precisam", "precisa"),
    ("têm", "tem"),
    ("estão", "está"),
    ("são", "é"),
];

const PARA_MIM_INFINITIVES: &[&str] = &[
    "fazer",
    "ir",
    "ver",
    "ler",
    "falar",
    "trabalhar",
    "entregar",
    "revisar",
    "sair",
    "poder",
    "comprar",
    "enviar",
];

const HOUVERAM_OBJECT_TRIGGERS: &[&str] = &[
    "problemas",
    "casos",
    "mudanças",
    "mudancas",
    "muitos",
    "muitas",
    "vários",
    "varios",
    "várias",
    "varias",
    "erros",
    "falhas",
    "dúvidas",
    "duvidas",
];

const FAZEM_COUNTS: &[&str] = &[
    "dois", "três", "tres", "quatro", "cinco", "muitos", "vários", "varios",
];

const FAZEM_TIME_UNITS: &[&str] = &["anos", "meses", "dias", "semanas", "horas"];

const MIM_OBJECT_VERBS: &[&str] = &["ajuda", "envia", "manda"];

const PREPOSITIONS_BEFORE_OBJECT_PRONOUN: &[&str] = &[
    "a", "ante", "após", "apos", "até", "ate", "com", "como", "conforme", "contra", "de", "em",
    "entre", "exceto", "mediante", "para", "perante", "por", "pra", "salvo", "segundo", "sem",
    "sobre",
];

const COMPOUND_SUBJECT_LINKERS: &[&str] = &["e", "ou", "nem", "com", "para", "por", "como"];

/// Nouns after `em baixo` where `baixo` acts as an adjective (`em baixo relevo`, `em baixo nível`).
const EM_BAIXO_ADJ_NOUNS: &[&str] = &[
    "astral",
    "calão",
    "calao",
    "consumo",
    "custo",
    "desempenho",
    "estágio",
    "estagio",
    "fluxo",
    "grau",
    "impacto",
    "índice",
    "indice",
    "nível",
    "nivel",
    "padrão",
    "padrao",
    "peso",
    "preço",
    "preco",
    "relevo",
    "rendimento",
    "risco",
    "teor",
    "volume",
];

#[derive(Debug)]
struct WordToken<'a> {
    start: usize,
    end: usize,
    raw: &'a str,
    lower: String,
    is_alpha: bool,
}

/// Returns `true` when `lang` is a Portuguese BCP-47/POSIX tag (`pt`, `pt-BR`, `pt_BR`, `pt-PT`).
pub(crate) fn is_pt_lang(lang: &str) -> bool {
    let trimmed = lang.trim();
    let Some(prefix) = trimmed.get(..2) else {
        return false;
    };
    prefix.eq_ignore_ascii_case("pt")
        && trimmed
            .as_bytes()
            .get(2)
            .is_none_or(|&b| matches!(b, b'-' | b'_'))
}

/// Runs all deterministic everyday PT-BR checks on a single sentence or paragraph.
pub(crate) fn check_sentence(sent_text: &str, lang: &str) -> Vec<RawFinding> {
    if !is_pt_lang(lang) || sent_text.is_empty() {
        return Vec::new();
    }

    let tokens = tokenize_words(sent_text);
    if tokens.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    check_unambiguous_accents(sent_text, &tokens, &mut out);
    check_single_word_traps(sent_text, &tokens, &mut out);
    check_pronoun_verb_agreement(sent_text, &tokens, &mut out);
    check_para_mim_infinitive(sent_text, &tokens, &mut out);
    check_impersonal_existential(sent_text, &tokens, &mut out);
    check_multiword_traps(sent_text, &tokens, &mut out);
    out
}

fn tokenize_words(text: &str) -> Vec<WordToken<'_>> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if ch.is_alphanumeric() {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(s) = start.take() {
            push_token(text, s, idx, &mut tokens);
        }
    }
    if let Some(s) = start {
        push_token(text, s, text.len(), &mut tokens);
    }
    tokens
}

fn push_token<'a>(text: &'a str, start: usize, end: usize, out: &mut Vec<WordToken<'a>>) {
    let Some(raw) = text.get(start..end) else {
        return;
    };
    out.push(WordToken {
        start,
        end,
        raw,
        lower: raw.to_lowercase(),
        is_alpha: raw.chars().all(char::is_alphabetic),
    });
}

fn check_unambiguous_accents(sent_text: &str, tokens: &[WordToken<'_>], out: &mut Vec<RawFinding>) {
    for tok in tokens {
        if !tok.is_alpha
            || !is_isolated_word(sent_text, tok.start, tok.end)
            || is_in_code_or_url(sent_text, tok.start, tok.end)
        {
            continue;
        }
        let Ok(idx) =
            PT_BR_UNAMBIGUOUS_ACCENTS.binary_search_by_key(&tok.lower.as_str(), |&(k, _)| k)
        else {
            continue;
        };
        let (_, accented) = PT_BR_UNAMBIGUOUS_ACCENTS[idx];
        let suggested = preserve_case(tok.raw, accented);
        if suggested == tok.raw {
            continue;
        }
        out.push(RawFinding {
            rule_id: "proof.spelling.pt_accent",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: tok.start,
            rel_end: tok.end,
            title: "Acentuação".to_owned(),
            explanation: format!(
                "A palavra `{}` requer acentuação gráfica: `{suggested}`.",
                tok.raw
            ),
            replacements: vec![Replacement::new(suggested)],
        });
    }
}

fn check_single_word_traps(sent_text: &str, tokens: &[WordToken<'_>], out: &mut Vec<RawFinding>) {
    for tok in tokens {
        if !tok.is_alpha
            || !is_isolated_word(sent_text, tok.start, tok.end)
            || is_in_code_or_url(sent_text, tok.start, tok.end)
        {
            continue;
        }
        let Ok(idx) =
            PT_BR_SINGLE_WORD_TRAPS.binary_search_by_key(&tok.lower.as_str(), |&(k, _, _)| k)
        else {
            continue;
        };
        let (_, replacement, explanation) = PT_BR_SINGLE_WORD_TRAPS[idx];
        let suggested = preserve_case(tok.raw, replacement);
        if suggested == tok.raw {
            continue;
        }
        out.push(RawFinding {
            rule_id: "proof.spelling.pt_everyday",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: tok.start,
            rel_end: tok.end,
            title: "Ortografia".to_owned(),
            explanation: explanation.to_owned(),
            replacements: vec![Replacement::new(suggested)],
        });
    }
}

fn check_pronoun_verb_agreement(
    sent_text: &str,
    tokens: &[WordToken<'_>],
    out: &mut Vec<RawFinding>,
) {
    check_two_token_agreement(sent_text, tokens, out);
    check_a_gente_agreement(sent_text, tokens, out);
}

fn check_two_token_agreement(sent_text: &str, tokens: &[WordToken<'_>], out: &mut Vec<RawFinding>) {
    for idx in 0..tokens.len().saturating_sub(1) {
        let subj = &tokens[idx];
        let verb = &tokens[idx + 1];
        if !plain_space_between(sent_text, subj.end, verb.start)
            || is_in_code_or_url(sent_text, subj.start, verb.end)
        {
            continue;
        }
        let prev = idx
            .checked_sub(1)
            .filter(|&p| plain_space_between(sent_text, tokens[p].end, subj.start))
            .map(|p| tokens[p].lower.as_str());

        let (table, label): (&[(&str, &str)], &str) = match subj.lower.as_str() {
            "nós" if !prev.is_some_and(|w| PREPOSITIONS_BEFORE_OBJECT_PRONOUN.contains(&w)) => {
                (NOS_VERB_FIXES, "1.ª pessoa do plural")
            }
            "eu" if prev != Some("como") => (EU_VERB_FIXES, "1.ª pessoa do singular"),
            "você" if !prev.is_some_and(|w| COMPOUND_SUBJECT_LINKERS.contains(&w)) => {
                (VOCE_VERB_FIXES, "3.ª pessoa do singular")
            }
            _ => continue,
        };

        let Some(&(_, fixed_verb)) = table.iter().find(|&&(bad, _)| bad == verb.lower) else {
            continue;
        };
        let suggested = preserve_case(verb.raw, fixed_verb);
        out.push(RawFinding {
            rule_id: "grammar.pt_everyday_agreement",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: verb.start,
            rel_end: verb.end,
            title: "Concordância verbal".to_owned(),
            explanation: format!(
                "Com o sujeito `{}`, conjugue o verbo na {label} (`{suggested}`).",
                subj.lower
            ),
            replacements: vec![Replacement::new(suggested)],
        });
    }
}

fn check_a_gente_agreement(sent_text: &str, tokens: &[WordToken<'_>], out: &mut Vec<RawFinding>) {
    for idx in 0..tokens.len().saturating_sub(2) {
        let art = &tokens[idx];
        let noun = &tokens[idx + 1];
        let verb = &tokens[idx + 2];
        if art.lower != "a" || noun.lower != "gente" {
            continue;
        }
        if !plain_space_between(sent_text, art.end, noun.start)
            || !plain_space_between(sent_text, noun.end, verb.start)
            || is_in_code_or_url(sent_text, art.start, verb.end)
        {
            continue;
        }
        let Some(&(_, fixed_verb)) = A_GENTE_VERB_FIXES
            .iter()
            .find(|&&(bad, _)| bad == verb.lower)
        else {
            continue;
        };
        let suggested = preserve_case(verb.raw, fixed_verb);
        out.push(RawFinding {
            rule_id: "grammar.pt_everyday_agreement",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: verb.start,
            rel_end: verb.end,
            title: "Concordância verbal".to_owned(),
            explanation: format!(
                "A expressão `a gente` concorda na 3.ª pessoa do singular (`a gente {suggested}`)."
            ),
            replacements: vec![Replacement::new(suggested)],
        });
    }
}

const PARA_MIM_ADJECTIVAL_PREDICATES: &[&str] = &[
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

fn check_para_mim_infinitive(sent_text: &str, tokens: &[WordToken<'_>], out: &mut Vec<RawFinding>) {
    for idx in 0..tokens.len().saturating_sub(2) {
        let prep = &tokens[idx];
        let pron = &tokens[idx + 1];
        let verb = &tokens[idx + 2];
        if (prep.lower != "para" && prep.lower != "pra") || pron.lower != "mim" {
            continue;
        }
        if !plain_space_between(sent_text, prep.end, pron.start)
            || !plain_space_between(sent_text, pron.end, verb.start)
            || is_in_code_or_url(sent_text, prep.start, verb.end)
        {
            continue;
        }
        let preceded_by_predicate = idx
            .checked_sub(1)
            .filter(|&p| plain_space_between(sent_text, tokens[p].end, prep.start))
            .is_some_and(|p| PARA_MIM_ADJECTIVAL_PREDICATES.contains(&tokens[p].lower.as_str()));
        if preceded_by_predicate {
            continue;
        }
        if !PARA_MIM_INFINITIVES.contains(&verb.lower.as_str()) {
            continue;
        }
        let suggested = preserve_case(pron.raw, "eu");
        out.push(RawFinding {
            rule_id: "grammar.pt_everyday_pronoun",
            category: IssueCategory::SpellingAndGrammar,
            severity: Severity::Warning,
            confidence: Confidence::High,
            rel_start: pron.start,
            rel_end: pron.end,
            title: "Uso do pronome".to_owned(),
            explanation: format!(
                "Antes de verbo no infinitivo (`{}`), use o pronome sujeito `eu` (`{} eu {}`).",
                verb.raw, prep.lower, verb.lower
            ),
            replacements: vec![Replacement::new(suggested)],
        });
    }
}

fn check_impersonal_existential(
    sent_text: &str,
    tokens: &[WordToken<'_>],
    out: &mut Vec<RawFinding>,
) {
    for idx in 0..tokens.len().saturating_sub(1) {
        let verb = &tokens[idx];
        let next = &tokens[idx + 1];
        if verb.lower == "houveram"
            && plain_space_between(sent_text, verb.end, next.start)
            && !is_in_code_or_url(sent_text, verb.start, next.end)
            && HOUVERAM_OBJECT_TRIGGERS.contains(&next.lower.as_str())
        {
            let suggested = preserve_case(verb.raw, "houve");
            out.push(RawFinding {
                rule_id: "grammar.pt_everyday_existential",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: verb.start,
                rel_end: verb.end,
                title: "Verbo impessoal".to_owned(),
                explanation:
                    "No sentido de existir, o verbo `haver` é impessoal e fica no singular (`houve`)."
                        .to_owned(),
                replacements: vec![Replacement::new(suggested)],
            });
        }
    }

    for idx in 0..tokens.len().saturating_sub(2) {
        let verb = &tokens[idx];
        let count = &tokens[idx + 1];
        let unit = &tokens[idx + 2];
        if verb.lower != "fazem" {
            continue;
        }
        if !plain_space_between(sent_text, verb.end, count.start)
            || !plain_space_between(sent_text, count.end, unit.start)
            || is_in_code_or_url(sent_text, verb.start, unit.end)
        {
            continue;
        }
        let is_count = count.raw.chars().all(|c| c.is_ascii_digit())
            || FAZEM_COUNTS.contains(&count.lower.as_str());
        if is_count && FAZEM_TIME_UNITS.contains(&unit.lower.as_str()) {
            let suggested = preserve_case(verb.raw, "faz");
            out.push(RawFinding {
                rule_id: "grammar.pt_everyday_existential",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: verb.start,
                rel_end: verb.end,
                title: "Verbo impessoal".to_owned(),
                explanation:
                    "Indicando tempo decorrido, o verbo `fazer` é impessoal e permanece no singular (`faz`)."
                        .to_owned(),
                replacements: vec![Replacement::new(suggested)],
            });
        }
    }
}

fn check_multiword_traps(sent_text: &str, tokens: &[WordToken<'_>], out: &mut Vec<RawFinding>) {
    for idx in 0..tokens.len().saturating_sub(1) {
        let first = &tokens[idx];
        let second = &tokens[idx + 1];
        if !plain_space_between(sent_text, first.end, second.start)
            || is_in_code_or_url(sent_text, first.start, second.end)
        {
            continue;
        }
        if first.lower == "em" && second.lower == "baixo" {
            let followed_by_noun = tokens
                .get(idx + 2)
                .filter(|next| plain_space_between(sent_text, second.end, next.start))
                .is_some_and(|next| EM_BAIXO_ADJ_NOUNS.contains(&next.lower.as_str()));
            if !followed_by_noun && let Some(orig) = sent_text.get(first.start..second.end) {
                let suggested = preserve_case(orig, "embaixo");
                out.push(RawFinding {
                    rule_id: "proof.spelling.pt_everyday",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: first.start,
                    rel_end: second.end,
                    title: "Ortografia".to_owned(),
                    explanation: "Como advérbio de lugar, escreva junto: `embaixo`.".to_owned(),
                    replacements: vec![Replacement::new(suggested)],
                });
            }
        } else if first.lower == "à" && second.lower == "partir" {
            if let Some(orig) = sent_text.get(first.start..second.end) {
                let suggested = preserve_case(orig, "a partir");
                out.push(RawFinding {
                    rule_id: "grammar.pt_everyday_crase",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: first.start,
                    rel_end: second.end,
                    title: "Uso da crase".to_owned(),
                    explanation: "Não ocorre crase antes de verbo no infinitivo (`a partir`)."
                        .to_owned(),
                    replacements: vec![Replacement::new(suggested)],
                });
            }
        } else if first.lower == "entre"
            && second.lower == "eu"
            && let Some(conj) = tokens.get(idx + 2)
            && conj.lower == "e"
            && plain_space_between(sent_text, second.end, conj.start)
            && !is_in_code_or_url(sent_text, first.start, conj.end)
        {
            let suggested = preserve_case(second.raw, "mim");
            out.push(RawFinding {
                rule_id: "grammar.pt_everyday_pronoun",
                category: IssueCategory::SpellingAndGrammar,
                severity: Severity::Warning,
                confidence: Confidence::High,
                rel_start: second.start,
                rel_end: second.end,
                title: "Uso do pronome".to_owned(),
                explanation:
                    "Após a preposição `entre`, use o pronome oblíquo `mim` (`entre mim e ...`)."
                        .to_owned(),
                replacements: vec![Replacement::new(suggested)],
            });
        } else if first.lower == "mim" && MIM_OBJECT_VERBS.contains(&second.lower.as_str()) {
            let preceded_by_prep = idx
                .checked_sub(1)
                .filter(|&p| plain_space_between(sent_text, tokens[p].end, first.start))
                .is_some_and(|p| {
                    PREPOSITIONS_BEFORE_OBJECT_PRONOUN.contains(&tokens[p].lower.as_str())
                });
            if !preceded_by_prep {
                let suggested = preserve_case(first.raw, "me");
                out.push(RawFinding {
                    rule_id: "grammar.pt_everyday_pronoun",
                    category: IssueCategory::SpellingAndGrammar,
                    severity: Severity::Warning,
                    confidence: Confidence::High,
                    rel_start: first.start,
                    rel_end: first.end,
                    title: "Uso do pronome".to_owned(),
                    explanation: format!(
                        "Antes do verbo `{}`, use o pronome oblíquo átono `me` (`me {}`).",
                        second.lower, second.lower
                    ),
                    replacements: vec![Replacement::new(suggested)],
                });
            }
        }
    }
}

fn plain_space_between(text: &str, left_end: usize, right_start: usize) -> bool {
    text.get(left_end..right_start)
        .is_some_and(|gap| !gap.is_empty() && gap.chars().all(|c| c == ' ' || c == '\t'))
}

fn is_isolated_word(text: &str, start: usize, end: usize) -> bool {
    let prev = text.get(..start).and_then(|s| s.chars().next_back());
    let next = text.get(end..).and_then(|s| s.chars().next());
    !matches!(prev, Some('\'' | '’' | '-' | '_' | '/' | '\\' | '@'))
        && !matches!(next, Some('\'' | '’' | '-' | '_' | '/' | '\\' | '@'))
}

fn is_in_code_or_url(text: &str, start: usize, end: usize) -> bool {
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
    let raw_token = text.get(tok_start..tok_end).unwrap_or("");
    if raw_token.contains("://")
        || raw_token.starts_with("www.")
        || raw_token.contains('@')
        || raw_token.contains('/')
        || raw_token.contains('\\')
        || raw_token.contains('_')
    {
        return true;
    }
    has_interior_dot_alnum(raw_token)
}

fn has_interior_dot_alnum(token: &str) -> bool {
    let bytes = token.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'.' && idx > 0 && bytes.get(idx + 1).is_some_and(u8::is_ascii_alphanumeric) {
            return true;
        }
    }
    false
}

fn preserve_case(orig: &str, replacement: &str) -> String {
    let mut alpha_count = 0usize;
    let mut all_upper = true;
    for ch in orig.chars().filter(|c| c.is_alphabetic()) {
        alpha_count = alpha_count.saturating_add(1);
        if !ch.is_uppercase() {
            all_upper = false;
            break;
        }
    }
    if alpha_count >= 2 && all_upper {
        return replacement.to_uppercase();
    }
    let first_upper = orig.chars().next().is_some_and(char::is_uppercase);
    if !first_upper {
        return replacement.to_owned();
    }
    let mut chars = replacement.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use grammarcraft_core::{
        Document, IgnoredIssueKey, IgnoredIssueSet, PersonalDictionary, StyleGuide, WritingGoals,
    };

    use super::{PT_BR_SINGLE_WORD_TRAPS, PT_BR_UNAMBIGUOUS_ACCENTS, check_sentence, is_pt_lang};
    use crate::AnalysisEngine;

    #[test]
    fn tables_are_strictly_sorted_and_non_ambiguous() {
        assert!(
            PT_BR_UNAMBIGUOUS_ACCENTS.len() >= 180,
            "expected at least 180 unambiguous accents, got {}",
            PT_BR_UNAMBIGUOUS_ACCENTS.len()
        );
        for win in PT_BR_UNAMBIGUOUS_ACCENTS.windows(2) {
            assert!(
                win[0].0 < win[1].0,
                "accent table out of order or duplicate: {:?} >= {:?}",
                win[0].0,
                win[1].0
            );
        }
        for win in PT_BR_SINGLE_WORD_TRAPS.windows(2) {
            assert!(
                win[0].0 < win[1].0,
                "trap table out of order or duplicate: {:?} >= {:?}",
                win[0].0,
                win[1].0
            );
        }
        let forbidden_homographs = [
            "e",
            "a",
            "o",
            "as",
            "os",
            "esta",
            "este",
            "nos",
            "pais",
            "sabia",
            "secretaria",
            "seria",
            "media",
            "duvida",
            "divida",
            "pratica",
            "publica",
            "publico",
            "numero",
            "calculo",
            "analise",
            "critica",
            "fabrica",
            "musica",
            "inicio",
            "negocio",
            "beneficio",
            "referencia",
            "experiencia",
            "sequencia",
            "evidencia",
            "agencia",
            "forca",
        ];
        for word in forbidden_homographs {
            assert!(
                PT_BR_UNAMBIGUOUS_ACCENTS
                    .binary_search_by_key(&word, |&(k, _)| k)
                    .is_err(),
                "ambiguous homograph `{word}` must not appear in PT_BR_UNAMBIGUOUS_ACCENTS"
            );
        }
    }

    #[test]
    fn runs_only_for_portuguese_language_tags() {
        assert!(is_pt_lang("pt"));
        assert!(is_pt_lang("pt-BR"));
        assert!(is_pt_lang("pt_BR"));
        assert!(is_pt_lang("PT-PT"));
        assert!(!is_pt_lang("en-US"));
        assert!(!is_pt_lang("es-ES"));
        assert!(!is_pt_lang("fr-FR"));

        assert!(check_sentence("Nos vai amanha nao voce.", "en-US").is_empty());
        assert!(check_sentence("Nós vai revisar o contrato amanha.", "es-ES").is_empty());
        assert!(!check_sentence("Nós vai revisar o contrato amanha.", "pt-BR").is_empty());
    }

    #[test]
    fn nos_vai_revisar_o_contrato_amanha_produces_both_issues_in_fast_and_full()
    -> Result<(), String> {
        let text = "Nós vai revisar o contrato amanha.";
        let mut doc = Document::new();
        doc.set_text(text).map_err(|e| e.to_string())?;

        let mut engine = AnalysisEngine::new();
        let dict = PersonalDictionary::new();
        let ignored = IgnoredIssueSet::new();
        let guide = StyleGuide::new();
        let goals = WritingGoals::default();

        for fast in [true, false] {
            let report = if fast {
                engine.analyze_fast(&doc, Some("pt-BR"), goals, &dict, &ignored, &guide)
            } else {
                engine.analyze(&doc, Some("pt-BR"), goals, &dict, &ignored, &guide)
            }
            .map_err(|e| e.to_string())?;

            let vai_hit = report.issues.iter().find(|i| {
                i.span.slice(text).ok() == Some("vai")
                    && i.replacements.first().map(|r| r.text.as_str()) == Some("vamos")
            });
            let amanha_hit = report.issues.iter().find(|i| {
                i.span.slice(text).ok() == Some("amanha")
                    && i.replacements.first().map(|r| r.text.as_str()) == Some("amanhã")
            });
            assert!(
                vai_hit.is_some(),
                "expected `vai -> vamos` (fast={fast}), got {:?}",
                report.issues
            );
            assert!(
                amanha_hit.is_some(),
                "expected `amanha -> amanhã` (fast={fast}), got {:?}",
                report.issues
            );
            assert_eq!(
                report.issues.len(),
                2,
                "expected no duplicate overlapping issues (fast={fast}), got {:?}",
                report.issues
            );
        }
        Ok(())
    }

    #[test]
    fn preserves_capitalization_for_accents_and_traps() {
        let hits = check_sentence("Nao, VOCE tambem precisa do Relatorio amanha.", "pt-BR");
        let pairs: Vec<(String, String)> = hits
            .iter()
            .filter_map(|f| {
                let orig =
                    "Nao, VOCE tambem precisa do Relatorio amanha.".get(f.rel_start..f.rel_end)?;
                let repl = f.replacements.first()?.text.as_str();
                Some((orig.to_owned(), repl.to_owned()))
            })
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("Nao".to_owned(), "Não".to_owned()),
                ("VOCE".to_owned(), "VOCÊ".to_owned()),
                ("tambem".to_owned(), "também".to_owned()),
                ("Relatorio".to_owned(), "Relatório".to_owned()),
                ("amanha".to_owned(), "amanhã".to_owned()),
            ]
        );
    }

    #[test]
    fn detects_everyday_verbal_agreement_and_pronoun_and_existential_rules() {
        let cases = [
            ("Nós foi ao escritório ontem.", "foi", "fomos"),
            ("Nós fez o relatório cedo.", "fez", "fizemos"),
            ("Nós tem tempo hoje.", "tem", "temos"),
            ("Nós está pronto.", "está", "estamos"),
            ("Nós pode ajudar agora.", "pode", "podemos"),
            ("Nós precisa confirmar.", "precisa", "precisamos"),
            ("Nós quer participar.", "quer", "queremos"),
            ("Nós é da equipe.", "é", "somos"),
            ("Nós era vizinhos.", "era", "éramos"),
            ("A gente vamos sair cedo.", "vamos", "vai"),
            ("A gente fomos ontem.", "fomos", "foi"),
            ("A gente fizemos o teste.", "fizemos", "fez"),
            ("A gente estamos prontos.", "estamos", "está"),
            ("A gente temos dúvidas.", "temos", "tem"),
            ("A gente podemos ir.", "podemos", "pode"),
            ("A gente precisamos revisar.", "precisamos", "precisa"),
            ("A gente somos amigos.", "somos", "é"),
            ("Eu precisa entregar hoje.", "precisa", "preciso"),
            ("Eu vai confirmar agora.", "vai", "vou"),
            ("Eu fez a entrega.", "fez", "fiz"),
            ("Eu está esperando.", "está", "estou"),
            ("Eu tem certeza.", "tem", "tenho"),
            ("Eu pode revisar.", "pode", "posso"),
            ("Eu quer ajudar.", "quer", "quero"),
            ("Eu foi lá ontem.", "foi", "fui"),
            ("Você podem entrar agora.", "podem", "pode"),
            ("Você precisam revisar.", "precisam", "precisa"),
            ("Você têm razão.", "têm", "tem"),
            ("Você estão prontos.", "estão", "está"),
            ("Você são ótimos.", "são", "é"),
            ("Deixe para mim fazer o envio.", "mim", "eu"),
            ("Trouxe o link para mim enviar.", "mim", "eu"),
            ("Houveram problemas na entrega.", "Houveram", "Houve"),
            ("Houveram várias mudanças ontem.", "Houveram", "Houve"),
            ("Fazem dois anos que moro aqui.", "Fazem", "Faz"),
            ("Fazem muitos meses desde a troca.", "Fazem", "Faz"),
        ];

        for (sent, exp_orig, exp_repl) in cases {
            let hits = check_sentence(sent, "pt-BR");
            let matched = hits.iter().any(|f| {
                sent.get(f.rel_start..f.rel_end) == Some(exp_orig)
                    && f.replacements.first().map(|r| r.text.as_str()) == Some(exp_repl)
            });
            assert!(
                matched,
                "expected `{exp_orig} -> {exp_repl}` in `{sent}`, got {hits:?}"
            );
        }
    }

    #[test]
    fn detects_everyday_spelling_and_spacing_traps() {
        let cases = [
            ("Concerteza vamos fechar.", "Concerteza", "Com certeza"),
            ("Derrepente choveu forte.", "Derrepente", "De repente"),
            ("Derepente parou tudo.", "Derepente", "De repente"),
            ("Envie porfavor hoje.", "porfavor", "por favor"),
            ("Olhe em baixo da mesa.", "em baixo", "embaixo"),
            ("À partir de segunda.", "À partir", "A partir"),
            ("Enviamos atravez do portal.", "atravez", "através"),
            ("Sem excessão alguma.", "excessão", "exceção"),
            ("Isso é um previlégio.", "previlégio", "privilégio"),
            ("Evento beneficiente anual.", "beneficiente", "beneficente"),
            ("Tem menas gente hoje.", "menas", "menos"),
            ("Espero que seje ótimo.", "seje", "seja"),
            ("Espero que esteje bem.", "esteje", "esteja"),
            ("Mim ajuda com o texto.", "Mim", "Me"),
            ("Você mim envia o arquivo?", "mim", "me"),
            ("Ele mim manda o resumo.", "mim", "me"),
        ];

        for (sent, exp_orig, exp_repl) in cases {
            let hits = check_sentence(sent, "pt-BR");
            let matched = hits.iter().any(|f| {
                sent.get(f.rel_start..f.rel_end) == Some(exp_orig)
                    && f.replacements.first().map(|r| r.text.as_str()) == Some(exp_repl)
            });
            assert!(
                matched,
                "expected `{exp_orig} -> {exp_repl}` in `{sent}`, got {hits:?}"
            );
        }
    }

    #[test]
    fn zero_false_positives_on_valid_unaccented_homographs_and_guarded_constructions() {
        let valid_sentences = [
            "Ele duvida do prazo, mas ela pratica todos os dias.",
            "Ele publica o relatório hoje e espero que ele analise tudo.",
            "Ela seria a melhor escolha para esta casa.",
            "Nos documentos oficiais, o país cresceu como ela sabia.",
            "A secretaria media o terreno enquanto eu inicio o projeto.",
            "Eu negocio com o cliente e eu calculo o valor exato.",
            "Divida o valor em duas partes iguais.",
            "O texto referencia a seção correta e evidencia o ganho.",
            "Para nós é muito importante continuar.",
            "Por nós foi uma ótima escolha.",
            "Entre nós tem respeito e confiança.",
            "Alguém como eu pode ajudar hoje.",
            "Ele e você podem revisar o texto juntos.",
            "Maria e você estão convidados para a reunião.",
            "Esculpido em baixo relevo e programado em baixo nível.",
            "Isso para mim ajuda muito no trabalho.",
            "Veja https://exemplo.com/reuniao/amanha e `nao_mudar` no relatorio.pdf.",
            "Contato por contato@reuniao.org ou caminho docs/relatorio.",
        ];

        for sent in valid_sentences {
            let hits = check_sentence(sent, "pt-BR");
            assert!(
                hits.is_empty(),
                "expected 0 false positives for `{sent}`, got {hits:?}"
            );
        }
    }

    #[test]
    fn respects_personal_dictionary_and_ignored_issue_set() -> Result<(), String> {
        let text = "Nosso relatorio sai amanha.";
        let mut doc = Document::new();
        doc.set_text(text).map_err(|e| e.to_string())?;

        let mut engine = AnalysisEngine::new();
        let mut dict = PersonalDictionary::new();
        dict.add("relatorio").map_err(|e| e.to_string())?;

        let mut ignored = IgnoredIssueSet::new();
        let amanha_start = text
            .find("amanha")
            .ok_or_else(|| "amanha must exist".to_owned())?;
        let key = IgnoredIssueKey::new("proof.spelling.pt_accent", amanha_start, "amanha")
            .map_err(|e| e.to_string())?;
        ignored.ignore(key).map_err(|e| e.to_string())?;

        let guide = StyleGuide::new();
        let report = engine
            .analyze_fast(
                &doc,
                Some("pt-BR"),
                WritingGoals::default(),
                &dict,
                &ignored,
                &guide,
            )
            .map_err(|e| e.to_string())?;

        assert!(
            report
                .issues
                .iter()
                .all(|i| i.span.slice(text).ok() != Some("relatorio")),
            "PersonalDictionary must suppress `relatorio`, got {:?}",
            report.issues
        );
        assert!(
            report
                .issues
                .iter()
                .all(|i| i.rule_id != "proof.spelling.pt_accent"),
            "IgnoredIssueSet must suppress `amanha`, got {:?}",
            report.issues
        );
        Ok(())
    }

    #[test]
    fn catches_entre_eu_e_expanded_a_gente_and_spacing_traps_without_predicate_fp() {
        let entre = check_sentence("Isso fica entre eu e você.", "pt-BR");
        assert!(
            entre
                .iter()
                .any(|f| f.replacements.first().map(|r| r.text.as_str()) == Some("mim")),
            "expected `entre eu e` -> `mim`, got {entre:?}"
        );
        let entre_inf = check_sentence("A escolha entre eu fazer e desistir foi difícil.", "pt-BR");
        assert!(
            entre_inf.is_empty(),
            "must not flag `entre eu fazer`, got {entre_inf:?}"
        );

        for (sent, expected) in [
            ("A gente queremos terminar hoje.", "quer"),
            ("A gente sabemos o caminho.", "sabe"),
            ("A gente estávamos esperando.", "estava"),
            ("A gente tínhamos certeza.", "tinha"),
            ("A gente devemos revisar isso.", "deve"),
            ("A gente conseguimos resolver.", "consegue"),
            ("Vamos começar apartir de segunda.", "a partir"),
            ("Ele tentou denovo ontem.", "de novo"),
            ("Não sei porisso perguntei.", "por isso"),
        ] {
            let hits = check_sentence(sent, "pt-BR");
            assert!(
                hits.iter()
                    .any(|f| f.replacements.first().map(|r| r.text.as_str()) == Some(expected)),
                "expected `{expected}` for `{sent}`, got {hits:?}"
            );
        }

        for valid in [
            "Foi difícil para mim dizer não.",
            "É difícil para mim falar sobre isso.",
            "Está fora de questão para mim fazer isso hoje.",
        ] {
            let hits = check_sentence(valid, "pt-BR");
            assert!(
                hits.is_empty(),
                "expected 0 FP on adjectival predicate `{valid}`, got {hits:?}"
            );
        }
    }
}
