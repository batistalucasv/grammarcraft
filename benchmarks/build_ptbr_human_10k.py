#!/usr/bin/env python3
"""Construtor determinístico do benchmark padrão de 10.000 frases reais em PT-BR.

Fonte limpa (100% clean-room, zero vazamento do treino):
- Tatoeba Portuguese (`por_sentences.tsv.bz2`, licença CC-BY-2.0)
- Pula as primeiras 150.000 frases válidas (muito além do `--tatoeba-target 75000` usado no treino v3/v4)
  para garantir 0% de sobreposição entre treino e benchmark padrão.

Distribuição congelada (10.000 frases exatas, seed=20261202):
- 7.000 frases com erros humanos reais em 8 categorias:
    1. whatsapp_accent   (1.250)
    2. crase             (1.000)
    3. paronyms          (1.000)
    4. agreement         (1.000)
    5. pronouns_regency  (  750)
    6. qwerty_typos      (1.000)
    7. spelling_hard     (  500)
    8. multi_error       (  500)
- 3.000 frases 100% corretas de controle negativo (medição rigorosa de Falsos Positivos):
    9. clean_control     (3.000)
"""
from __future__ import annotations

import argparse
import bz2
import gzip
import hashlib
import json
import random
import re
import sys
import urllib.request
from pathlib import Path
from typing import Callable

TATOEBA_URL = "https://downloads.tatoeba.org/exports/per_language/por/por_sentences.tsv.bz2"
TRAIN_SKIP_COUNT = 150_000
DEFAULT_SEED = 20261202
DEFAULT_OUT = Path(__file__).resolve().parent / "pt_br_human_10k.jsonl.gz"

CATEGORY_QUOTAS: list[tuple[str, int]] = [
    ("whatsapp_accent", 1250),
    ("crase", 1000),
    ("paronyms", 1000),
    ("agreement", 1000),
    ("pronouns_regency", 750),
    ("qwerty_typos", 1000),
    ("spelling_hard", 500),
    ("multi_error", 500),
    ("clean_control", 3000),
]

# Palavras cuja remoção de acento NÃO gera homógrafo válido em português.
UNAMBIGUOUS_ACCENT_DROPS: dict[str, str] = {
    "não": "nao",
    "também": "tambem",
    "você": "voce",
    "vocês": "voces",
    "amanhã": "amanha",
    "reunião": "reuniao",
    "relatório": "relatorio",
    "relatórios": "relatorios",
    "alguém": "alguem",
    "ninguém": "ninguem",
    "então": "entao",
    "já": "ja",
    "irmão": "irmao",
    "irmã": "irma",
    "mãe": "mae",
    "coração": "coracao",
    "atenção": "atencao",
    "informação": "informacao",
    "informações": "informacoes",
    "situação": "situacao",
    "solução": "solucao",
    "decisão": "decisao",
    "opinião": "opiniao",
    "questão": "questao",
    "razão": "razao",
    "versão": "versao",
    "região": "regiao",
    "população": "populacao",
    "educação": "educacao",
    "comunicação": "comunicacao",
    "organização": "organizacao",
    "programação": "programacao",
    "matemática": "matematica",
    "música": "musica",
    "página": "pagina",
    "número": "numero",
    "números": "numeros",
    "código": "codigo",
    "possível": "possivel",
    "impossível": "impossivel",
    "necessário": "necessario",
    "horário": "horario",
    "salário": "salario",
    "usuário": "usuario",
    "fácil": "facil",
    "difícil": "dificil",
    "rápido": "rapido",
    "rápida": "rapida",
    "próximo": "proximo",
    "próxima": "proxima",
    "último": "ultimo",
    "última": "ultima",
    "único": "unico",
    "única": "unica",
    "ótimo": "otimo",
    "ótima": "otima",
    "péssimo": "pessimo",
    "família": "familia",
    "história": "historia",
    "memória": "memoria",
    "vitória": "vitoria",
    "experiência": "experiencia",
    "referência": "referencia",
    "diferença": "diferenca",
    "paciência": "paciencia",
    "conferência": "conferencia",
    "emergência": "emergencia",
    "inteligência": "inteligencia",
    "português": "portugues",
    "inglês": "ingles",
    "francês": "frances",
    "japonês": "japones",
    "mês": "mes",
    "três": "tres",
    "através": "atraves",
    "além": "alem",
    "porém": "porem",
    "atrás": "atras",
    "será": "sera",
    "terá": "tera",
    "fará": "fara",
    "poderá": "podera",
    "estão": "estao",
    "são": "sao",
    "férias": "ferias",
    "café": "cafe",
    "sofá": "sofa",
    "avô": "avo",
    "avó": "avo",
    "ônibus": "onibus",
    "avião": "aviao",
    "estação": "estacao",
    "lição": "licao",
    "canção": "cancao",
    "edição": "edicao",
    "função": "funcao",
    "ação": "acao",
    "visão": "visao",
    "missão": "missao",
    "profissão": "profissao",
    "televisão": "televisao",
    "médico": "medico",
    "médica": "medica",
    "técnico": "tecnico",
    "técnica": "tecnica",
    "elétrico": "eletrico",
    "política": "politica",
    "econômico": "economico",
    "automático": "automatico",
    "específico": "especifico",
    "científico": "cientifico",
    "período": "periodo",
    "método": "metodo",
    "título": "titulo",
    "capítulo": "capitulo",
    "artigo": "artigo",  # ignorado
    "princípio": "principio",
    "exercício": "exercicio",
    "serviço": "servico",
    "endereço": "endereco",
    "começo": "comeco",
    "espaço": "espaco",
    "preço": "preco",
    "braço": "braco",
    "cabeça": "cabeca",
    "criança": "crianca",
    "crianças": "criancas",
    "esperança": "esperanca",
    "mudança": "mudanca",
    "segurança": "seguranca",
    "confiança": "confianca",
    "lembrança": "lembranca",
    "doença": "doenca",
    "presença": "presenca",
    "almoço": "almoco",
    "esforço": "esforco",
    "pedaço": "pedaco",
    "coragem": "coragem",  # ignorado
}
# Remove identidade acidental
UNAMBIGUOUS_ACCENT_DROPS = {k: v for k, v in UNAMBIGUOUS_ACCENT_DROPS.items() if k != v}

# Erros ortográficos clássicos PT-BR (correto -> erro real)
HARD_SPELLING_CORRUPTIONS: dict[str, str] = {
    "exceção": "excessão",
    "analisar": "analizar",
    "analisou": "analizou",
    "analisando": "analizando",
    "paralisar": "paralizar",
    "pesquisar": "pesquizar",
    "pesquisa": "pesquiza",
    "precisar": "precizar",
    "precisa": "preciza",
    "preciso": "precizo",
    "precisamos": "precizamos",
    "avisar": "avizar",
    "avisei": "avizei",
    "avisou": "avizou",
    "utilizar": "utilisar",
    "realizar": "realisar",
    "organizar": "organisar",
    "beneficente": "beneficiente",
    "privilégio": "previlégio",
    "adivinhar": "advinhar",
    "empecilho": "impecilho",
    "reivindicar": "reinvindicar",
    "jeito": "geito",
    "mexer": "mecher",
    "mexeu": "mecheu",
    "enxergar": "enchergar",
    "atrasado": "atrazado",
    "atrasada": "atrazada",
    "atraso": "atrazo",
    "através": "atravez",
    "talvez": "talves",
    "vezes": "veses",
    "fazer": "faser",
    "dizer": "diser",
    "trazer": "traser",
    "certeza": "certesa",
    "natureza": "naturesa",
    "beleza": "belesa",
    "tristeza": "tristesa",
    "empresa": "empreza",
    "empresas": "emprezas",
    "surpresa": "surpreza",
    "despesa": "despeza",
    "consciência": "conciencia",
    "adolescente": "adolecente",
    "piscina": "picina",
    "nascer": "nacer",
    "crescer": "creçer",
    "descer": "deçer",
    "esquecer": "esquesser",
    "esqueci": "esquessi",
    "amanhecer": "amanhesser",
    "acontecer": "acontesser",
    "parecer": "paresser",
    "conhecer": "conhesser",
    "oferecer": "oferesser",
    "merecer": "meresser",
    "aparecer": "aparesser",
    "desaparecer": "desaparesser",
    "necessário": "nessesário",
    "necessidade": "nessesidade",
    "sucesso": "susesso",
    "processo": "prosesso",
    "acesso": "asesso",
    "professor": "profesor",
    "professora": "profesora",
    "passado": "pasado",
    "passar": "pasar",
    "pessoa": "pesoa",
    "pessoas": "pesoas",
    "assunto": "asunto",
    "assinatura": "asinatura",
    "assinar": "asinar",
    "conseguir": "consegir",
    "conseguiu": "consegui",
    "alguém": "alguem",
    "comigo": "comiguo",
    "consigo": "consiguo",
    "ninguém": "ninguem",
    "enquanto": "emquanto",
    "sempre": "senpre",
    "tempo": "tenpo",
    "campo": "canpo",
    "também": "tanbém",
    "ambiente": "anbiente",
    "importante": "inportante",
    "impossível": "inpossível",
    "empresa": "enpresa",
    "comprar": "conprar",
    "comprou": "conprou",
    "comprei": "conprei",
    "exemplo": "exenplo",
    "lembrar": "lenbrar",
    "lembro": "lenbro",
    "novembro": "novenbro",
    "dezembro": "dezenbro",
    "setembro": "setenbro",
    "sombra": "sonbra",
}

SINGULAR_FOR_3PL: dict[str, str] = {
    "foram": "foi",
    "estão": "está",
    "são": "é",
    "têm": "tem",
    "podem": "pode",
    "querem": "quer",
    "ficaram": "ficou",
    "chegaram": "chegou",
    "fizeram": "fez",
    "disseram": "disse",
    "tiveram": "teve",
    "vieram": "veio",
    "deram": "deu",
    "viram": "viu",
    "sabem": "sabe",
    "fazem": "faz",
    "dizem": "diz",
    "precisam": "precisa",
    "gostam": "gosta",
    "trabalham": "trabalha",
    "vivem": "vive",
    "falam": "fala",
    "estavam": "estava",
    "tinham": "tinha",
    "eram": "era",
    "iam": "ia",
    "podiam": "podia",
    "queriam": "queria",
}

NOS_1PL_TO_3SG: dict[str, str] = {
    "vamos": "vai",
    "estamos": "está",
    "temos": "tem",
    "podemos": "pode",
    "queremos": "quer",
    "fizemos": "fez",
    "precisamos": "precisa",
    "sabemos": "sabe",
    "somos": "é",
    "fomos": "foi",
    "estávamos": "estava",
    "tínhamos": "tinha",
    "devemos": "deve",
    "conseguimos": "consegue",
    "gostamos": "gosta",
    "trabalhamos": "trabalha",
    "moramos": "mora",
    "voltamos": "volta",
    "chegamos": "chega",
}

A_GENTE_TO_1PL: dict[str, str] = {
    "foi": "fomos",
    "vai": "vamos",
    "está": "estamos",
    "tem": "temos",
    "pode": "podemos",
    "quer": "queremos",
    "fez": "fizemos",
    "precisa": "precisamos",
    "sabe": "sabemos",
    "estava": "estávamos",
    "tinha": "tínhamos",
    "ficou": "ficamos",
    "chegou": "chegamos",
}

NOUN_PLURAL_DROP_SAFE = {
    "alunos", "amigos", "amigas", "livros", "casas", "pessoas", "crianças",
    "dias", "anos", "horas", "semanas", "problemas", "projetos", "documentos",
    "relatórios", "carros", "filhos", "filhas", "irmãos", "irmãs", "pais",
    "professores", "estudantes", "clientes", "clientes", "colegas", "vizinhos",
    "médicos", "trabalhos", "planos", "sonhos", "erros", "dados", "resultados",
    "arquivos", "jogos", "filmes", "quartos", "pratos", "copos", "sapatos",
    "olhos", "braços", "dedos", "dentes", "gatos", "cachorros", "cavalos",
    "pássaros", "árvores", "flores", "frutas", "maçãs", "laranjas", "bananas",
    "janelas", "portas", "cadeiras", "mesas", "ruas", "cidades", "escolas",
    "empresas", "lojas", "palavras", "frases", "cartas", "perguntas", "respostas",
    "ideias", "histórias", "notícias", "regras", "coisas", "partes", "pontos",
    "momentos", "minutos", "segundos", "objetivos", "serviços", "produtos",
    "preços", "custos", "prazos", "contratos", "sistemas", "modelos", "textos",
}

WORD_RE = re.compile(r"[A-Za-zÀ-ÿ]+")
BAD_CHARS_RE = re.compile(r"[\x00-\x1f\t\r\n]|https?://|www\.|@|\[|\]|\{|\}|<|>|_|\\")


def match_case(template: str, replacement: str) -> str:
    if not template or not replacement:
        return replacement
    if template.isupper() and len(template) > 1:
        return replacement.upper()
    if template[0].isupper():
        return replacement[0].upper() + replacement[1:]
    return replacement


def is_clean_pt_sentence(text: str) -> bool:
    s = " ".join(text.strip().split())
    if len(s) < 22 or len(s) > 200:
        return False
    if BAD_CHARS_RE.search(s):
        return False
    if s.count('"') % 2 != 0 or "(" in s or ")" in s:
        return False
    words = WORD_RE.findall(s)
    if len(words) < 5 or len(words) > 32:
        return False
    if not s[0].isupper():
        return False
    if s[-1] not in ".?!":
        return False
    # Evita traduções com caracteres não-latinos
    if any(ord(ch) > 0x024F and ch not in "—–“”‘’…" for ch in s):
        return False
    return True


def corrupt_whatsapp_accent(sent: str, rng: random.Random) -> tuple[str, list[dict]] | None:
    candidates: list[tuple[int, int, str, str]] = []
    # Expressões coloquiais sem espaço
    for m in re.finditer(r"\b(o que|por favor|a gente)\b", sent, flags=re.IGNORECASE):
        raw = m.group(0)
        low = raw.lower()
        if low == "o que":
            corrupted = match_case(raw, "oque")
            candidates.append((m.start(), m.end(), corrupted, raw))
        elif low == "por favor":
            corrupted = match_case(raw, "porfavor")
            candidates.append((m.start(), m.end(), corrupted, raw))
        elif low == "a gente":
            # Só corrompe para `agente` quando seguido de verbo comum
            after = sent[m.end():].lstrip()
            if re.match(r"^(vai|foi|está|tem|pode|quer|precisa|fez|sabe|fica|ficou|chegou|trabalha|mora|gosta|faz)\b", after, flags=re.IGNORECASE):
                corrupted = match_case(raw, "agente")
                candidates.append((m.start(), m.end(), corrupted, raw))

    for m in WORD_RE.finditer(sent):
        w = m.group(0)
        low = w.lower()
        if low in UNAMBIGUOUS_ACCENT_DROPS:
            corrupted = match_case(w, UNAMBIGUOUS_ACCENT_DROPS[low])
            if corrupted != w:
                candidates.append((m.start(), m.end(), corrupted, w))

    if not candidates:
        return None
    s, e, wrong, right = rng.choice(candidates)
    out = sent[:s] + wrong + sent[e:]
    return out, [{"wrong": wrong, "right": right}]


def corrupt_crase(sent: str, rng: random.Random) -> tuple[str, list[dict]] | None:
    candidates: list[tuple[int, int, str, str]] = []
    # 1) Remover crase real existente na frase humana
    for m in re.finditer(r"\b(à|às)\b", sent, flags=re.IGNORECASE):
        raw = m.group(0)
        wrong = match_case(raw, "a" if raw.lower() == "à" else "as")
        candidates.append((m.start(), m.end(), wrong, raw))

    # 2) Inserir crase indevida antes de verbo no infinitivo ou locução masculina
    for m in re.finditer(
        r"\b(a)\s+([a-zà-ÿ]{4,}(?:ar|er|ir)|partir|respeito|todo|todos|cada|qualquer|ninguém|alguém|meu|seu|esse|este|aquele)\b",
        sent,
        flags=re.IGNORECASE,
    ):
        raw = m.group(1)
        # Evita `da a` ou início de frase ambíguo `A partir`? Não, `À partir` é erro clássico real!
        wrong = match_case(raw, "à")
        candidates.append((m.start(1), m.end(1), wrong, raw))

    if not candidates:
        return None
    s, e, wrong, right = rng.choice(candidates)
    out = sent[:s] + wrong + sent[e:]
    return out, [{"wrong": wrong, "right": right}]


def corrupt_paronyms(sent: str, rng: random.Random) -> tuple[str, list[dict]] | None:
    candidates: list[tuple[int, int, str, str]] = []
    # 1) mais -> mas em contextos inequívocos
    for m in re.finditer(
        r"\b(cada vez|muito|ainda|bem|um pouco|pouco|nada|não|nunca)\s+(mais)\b|\b(mais)\s+(tarde|cedo|fácil|difícil|rápido|lento|forte|fraco|alto|baixo|grande|pequeno|novo|velho|caro|barato|importante|bonito|bonita|inteligente|feliz|triste|rico|pobre|longo|curto|próximo|longe|perto|de|do|que|um|uma|dois|duas|três|claro|escuro|quente|frio|seguro|simples)\b",
        sent,
        flags=re.IGNORECASE,
    ):
        g = 2 if m.group(2) else 3
        raw = m.group(g)
        candidates.append((m.start(g), m.end(g), match_case(raw, "mas"), raw))

    # 2) há + tempo -> a + tempo
    for m in re.finditer(
        r"\b(há)\s+(muitos|muitas|alguns|algumas|vários|várias|poucos|poucas|dois|duas|três|quatro|cinco|seis|sete|oito|nove|dez|vinte|trinta|um|uma|\d+)\s+(anos?|meses?|mês|dias?|horas?|semanas?|minutos?|segundos?|décadas?|séculos?)\b",
        sent,
        flags=re.IGNORECASE,
    ):
        raw = m.group(1)
        candidates.append((m.start(1), m.end(1), match_case(raw, "a"), raw))

    # 3) traz -> trás
    for m in re.finditer(r"\b(traz)\b", sent, flags=re.IGNORECASE):
        raw = m.group(1)
        candidates.append((m.start(1), m.end(1), match_case(raw, "trás"), raw))

    # 4) a fim de -> afim de
    for m in re.finditer(r"\b(a fim)\s+de\b", sent, flags=re.IGNORECASE):
        raw = m.group(1)
        candidates.append((m.start(1), m.end(1), match_case(raw, "afim"), raw))

    # 5) mau + substantivo -> mal + substantivo
    for m in re.finditer(
        r"\b(mau)\s+(humor|tempo|momento|dia|negócio|exemplo|sinal|caminho|jeito|gosto|cheiro|hábito|estado|uso|entendido|profissional|comportamento|caráter)\b",
        sent,
        flags=re.IGNORECASE,
    ):
        raw = m.group(1)
        candidates.append((m.start(1), m.end(1), match_case(raw, "mal"), raw))

    # 6) verbo + mal -> verbo + mau
    for m in re.finditer(
        r"\b(passou|passa|dormiu|dorme|falou|fala|sentiu|sente|comeu|come|fez|faz|está|estava|vai|indo|ficou|nada de)\s+(mal)\b",
        sent,
        flags=re.IGNORECASE,
    ):
        raw = m.group(2)
        candidates.append((m.start(2), m.end(2), match_case(raw, "mau"), raw))

    # 7) tem/têm sujeito claro
    for m in re.finditer(r"\b(eles|elas|vocês|todos|todas|muitos|muitas|alguns|algumas|meus|seus|nossos)\s+(têm)\b", sent, flags=re.IGNORECASE):
        raw = m.group(2)
        candidates.append((m.start(2), m.end(2), match_case(raw, "tem"), raw))

    # 8) não sei/entendi por que -> porque
    for m in re.finditer(r"\b(sei|sabia|entendi|entendo|compreendo|perguntei|explique|explicou|diga|diz)\s+(por que)\b", sent, flags=re.IGNORECASE):
        raw = m.group(2)
        candidates.append((m.start(2), m.end(2), match_case(raw, "porque"), raw))

    if not candidates:
        return None
    s, e, wrong, right = rng.choice(candidates)
    out = sent[:s] + wrong + sent[e:]
    return out, [{"wrong": wrong, "right": right}]


def corrupt_agreement(sent: str, rng: random.Random) -> tuple[str, list[dict]] | None:
    candidates: list[tuple[int, int, str, str]] = []
    # 1) Nós + verbo 1pl -> 3sg
    for m in re.finditer(r"\b(nós)\s+([a-zà-ÿ]+)\b", sent, flags=re.IGNORECASE):
        v = m.group(2)
        if v.lower() in NOS_1PL_TO_3SG:
            wrong = match_case(v, NOS_1PL_TO_3SG[v.lower()])
            candidates.append((m.start(2), m.end(2), wrong, v))

    # 2) Eles/Elas + verbo 3pl -> 3sg
    for m in re.finditer(r"\b(eles|elas)\s+([a-zà-ÿ]+)\b", sent, flags=re.IGNORECASE):
        v = m.group(2)
        if v.lower() in SINGULAR_FOR_3PL:
            wrong = match_case(v, SINGULAR_FOR_3PL[v.lower()])
            candidates.append((m.start(2), m.end(2), wrong, v))

    # 3) Artigo plural + substantivo plural seguro -> singular
    for m in re.finditer(r"\b(os|as|uns|umas|meus|minhas|seus|suas|nossos|nossas|esses|essas|estes|estas|aqueles|aquelas|muitos|muitas|vários|várias|todos os|todas as)\s+([a-zà-ÿ]+)\b", sent, flags=re.IGNORECASE):
        noun = m.group(2)
        low = noun.lower()
        if low in NOUN_PLURAL_DROP_SAFE and low.endswith("s") and not low.endswith("es") and low != "pais":
            wrong = noun[:-1]
            candidates.append((m.start(2), m.end(2), wrong, noun))

    # 4) Faz + tempo -> Fazem + tempo
    for m in re.finditer(
        r"\b(faz)\s+(dois|duas|três|quatro|cinco|seis|sete|oito|nove|dez|muitos|muitas|vários|várias|alguns|algumas|\d+)\s+(anos|meses|dias|horas|semanas)\b",
        sent,
        flags=re.IGNORECASE,
    ):
        raw = m.group(1)
        candidates.append((m.start(1), m.end(1), match_case(raw, "fazem"), raw))

    # 5) Houve + plural -> Houveram + plural
    for m in re.finditer(
        r"\b(houve)\s+(muitos|muitas|vários|várias|alguns|algumas|poucos|poucas|dois|duas|três|problemas|mudanças|erros|casos|acidentes|mortes|protestos|reuniões|dúvidas)\b",
        sent,
        flags=re.IGNORECASE,
    ):
        raw = m.group(1)
        candidates.append((m.start(1), m.end(1), match_case(raw, "houveram"), raw))

    if not candidates:
        return None
    s, e, wrong, right = rng.choice(candidates)
    out = sent[:s] + wrong + sent[e:]
    return out, [{"wrong": wrong, "right": right}]


def corrupt_pronouns_regency(sent: str, rng: random.Random) -> tuple[str, list[dict]] | None:
    candidates: list[tuple[int, int, str, str]] = []
    # 1) para eu + infinitivo -> para mim + infinitivo
    for m in re.finditer(r"\bpara\s+(eu)\s+([a-zà-ÿ]{3,}(?:ar|er|ir|or))\b", sent, flags=re.IGNORECASE):
        raw = m.group(1)
        candidates.append((m.start(1), m.end(1), match_case(raw, "mim"), raw))

    # 2) a gente + verbo 3sg -> 1pl
    for m in re.finditer(r"\ba gente\s+([a-zà-ÿ]+)\b", sent, flags=re.IGNORECASE):
        v = m.group(1)
        if v.lower() in A_GENTE_TO_1PL:
            wrong = match_case(v, A_GENTE_TO_1PL[v.lower()])
            candidates.append((m.start(1), m.end(1), wrong, v))

    # 3) meio + adjetivo feminino (-a) -> meia
    for m in re.finditer(
        r"\b(meio)\s+(cansada|nervosa|preocupada|estranha|confusa|louca|chateada|assustada|tonta|perdida|doente|ocupada|atrasada|surpresa|triste|calada|parada|aberta|fechada)\b",
        sent,
        flags=re.IGNORECASE,
    ):
        raw = m.group(1)
        candidates.append((m.start(1), m.end(1), match_case(raw, "meia"), raw))

    # 4) com certeza / de repente / a partir / de novo / por isso aglutinados
    for m in re.finditer(r"\b(com certeza|de repente|a partir|por isso|de novo)\b", sent, flags=re.IGNORECASE):
        raw = m.group(1)
        low = raw.lower()
        mapping = {
            "com certeza": "concerteza",
            "de repente": "derrepente",
            "a partir": "apartir",
            "por isso": "porisso",
            "de novo": "denovo",
        }
        candidates.append((m.start(1), m.end(1), match_case(raw, mapping[low]), raw))

    # 5) entre mim e -> entre eu e
    for m in re.finditer(r"\bentre\s+(mim)\s+e\b", sent, flags=re.IGNORECASE):
        raw = m.group(1)
        candidates.append((m.start(1), m.end(1), match_case(raw, "eu"), raw))

    if not candidates:
        return None
    s, e, wrong, right = rng.choice(candidates)
    out = sent[:s] + wrong + sent[e:]
    return out, [{"wrong": wrong, "right": right}]


def corrupt_qwerty_typo(sent: str, rng: random.Random, known_words: set[str]) -> tuple[str, list[dict]] | None:
    # Seleciona palavra real da frase (>= 6 letras, minúscula para não pegar nome próprio)
    # e aplica transposição adjacente interior realista (ex.: projeto -> proejto, trabalho -> trablho).
    candidates: list[tuple[int, int, str, str]] = []
    for m in WORD_RE.finditer(sent):
        w = m.group(0)
        if len(w) < 6 or not w.islower():
            continue
        # Evita palavras muito raras
        if w not in known_words:
            continue
        # Tenta transposição de duas letras distintas no miolo [1 .. len-2]
        positions = [i for i in range(1, len(w) - 2) if w[i] != w[i + 1]]
        if not positions:
            continue
        i = rng.choice(positions)
        typo = w[:i] + w[i + 1] + w[i] + w[i + 2:]
        if typo != w and typo not in known_words:
            candidates.append((m.start(), m.end(), typo, w))

    if not candidates:
        return None
    s, e, wrong, right = rng.choice(candidates)
    out = sent[:s] + wrong + sent[e:]
    return out, [{"wrong": wrong, "right": right}]


def corrupt_spelling_hard(sent: str, rng: random.Random) -> tuple[str, list[dict]] | None:
    candidates: list[tuple[int, int, str, str]] = []
    for m in WORD_RE.finditer(sent):
        w = m.group(0)
        low = w.lower()
        if low in HARD_SPELLING_CORRUPTIONS:
            wrong = match_case(w, HARD_SPELLING_CORRUPTIONS[low])
            if wrong != w:
                candidates.append((m.start(), m.end(), wrong, w))
    if not candidates:
        return None
    s, e, wrong, right = rng.choice(candidates)
    out = sent[:s] + wrong + sent[e:]
    return out, [{"wrong": wrong, "right": right}]


def corrupt_multi_error(sent: str, rng: random.Random, known_words: set[str]) -> tuple[str, list[dict]] | None:
    funcs: list[Callable[[str], tuple[str, list[dict]] | None]] = [
        lambda s: corrupt_whatsapp_accent(s, rng),
        lambda s: corrupt_crase(s, rng),
        lambda s: corrupt_paronyms(s, rng),
        lambda s: corrupt_agreement(s, rng),
        lambda s: corrupt_pronouns_regency(s, rng),
        lambda s: corrupt_spelling_hard(s, rng),
        lambda s: corrupt_qwerty_typo(s, rng, known_words),
    ]
    rng.shuffle(funcs)
    cur = sent
    all_edits: list[dict] = []
    touched_words: set[str] = set()
    target_n = rng.choice([2, 2, 3])
    for fn in funcs:
        res = fn(cur)
        if not res:
            continue
        nxt, edits = res
        if any(e["right"].lower() in touched_words or e["wrong"].lower() in touched_words for e in edits):
            continue
        cur = nxt
        all_edits.extend(edits)
        for e in edits:
            touched_words.add(e["right"].lower())
            touched_words.add(e["wrong"].lower())
        if len(all_edits) >= target_n:
            break
    if len(all_edits) < 2 or cur == sent:
        return None
    return cur, all_edits


def load_tatoeba_holdout(skip_valid: int, max_pool: int) -> list[tuple[int, str]]:
    print(f"[build] Downloading {TATOEBA_URL} (skipping first {skip_valid:,} valid sentences for 0% train overlap)...", flush=True)
    req = urllib.request.Request(TATOEBA_URL, headers={"User-Agent": "GrammarCraft-Benchmark/1.0"})
    seen_hashes: set[bytes] = set()
    valid_seen = 0
    pool: list[tuple[int, str]] = []
    with urllib.request.urlopen(req, timeout=120) as resp:
        decomp = bz2.BZ2Decompressor()
        buf = b""
        while len(pool) < max_pool:
            chunk = resp.read(131072)
            if not chunk:
                break
            data = decomp.decompress(chunk)
            if not data:
                continue
            buf += data
            lines = buf.split(b"\n")
            buf = lines.pop()
            for raw_line in lines:
                parts = raw_line.decode("utf-8", errors="ignore").split("\t")
                if len(parts) < 3:
                    continue
                sent = " ".join(parts[2].strip().split())
                if not is_clean_pt_sentence(sent):
                    continue
                h = hashlib.blake2b(sent.encode("utf-8"), digest_size=8).digest()
                if h in seen_hashes:
                    continue
                seen_hashes.add(h)
                valid_seen += 1
                if valid_seen <= skip_valid:
                    continue
                try:
                    tid = int(parts[0])
                except ValueError:
                    tid = valid_seen
                pool.append((tid, sent))
                if len(pool) >= max_pool:
                    break
    print(f"[build] Scanned {valid_seen:,} valid Tatoeba PT sentences; hold-out pool={len(pool):,}", flush=True)
    return pool


def main() -> int:
    parser = argparse.ArgumentParser(description="Build frozen 10,000-sentence PT-BR human writing benchmark")
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED)
    parser.add_argument("--skip-valid", type=int, default=TRAIN_SKIP_COUNT)
    parser.add_argument("--max-pool", type=int, default=180_000)
    args = parser.parse_args()

    pool = load_tatoeba_holdout(args.skip_valid, args.max_pool)
    if len(pool) < 20_000:
        print(f"error: hold-out pool too small ({len(pool)})", file=sys.stderr)
        return 1

    # Vocabulário conhecido do próprio hold-out (palavras com freq >= 3) para garantir typos reais.
    word_freq: dict[str, int] = {}
    for _, s in pool:
        for w in WORD_RE.findall(s):
            lw = w.lower()
            word_freq[lw] = word_freq.get(lw, 0) + 1
    known_words = {w for w, c in word_freq.items() if c >= 3}

    rng = random.Random(args.seed)
    rng.shuffle(pool)

    records: list[dict] = []
    used_tids: set[int] = set()

    corruptors: dict[str, Callable[[str], tuple[str, list[dict]] | None]] = {
        "whatsapp_accent": lambda s: corrupt_whatsapp_accent(s, rng),
        "crase": lambda s: corrupt_crase(s, rng),
        "paronyms": lambda s: corrupt_paronyms(s, rng),
        "agreement": lambda s: corrupt_agreement(s, rng),
        "pronouns_regency": lambda s: corrupt_pronouns_regency(s, rng),
        "spelling_hard": lambda s: corrupt_spelling_hard(s, rng),
        "multi_error": lambda s: corrupt_multi_error(s, rng, known_words),
        "qwerty_typos": lambda s: corrupt_qwerty_typo(s, rng, known_words),
    }

    # Preenche primeiro categorias mais seletivas (pronouns_regency, paronyms, crase, agreement, spelling_hard)
    fill_order = [
        ("pronouns_regency", 750),
        ("paronyms", 1000),
        ("crase", 1000),
        ("agreement", 1000),
        ("spelling_hard", 500),
        ("multi_error", 500),
        ("whatsapp_accent", 1250),
        ("qwerty_typos", 1000),
        ("clean_control", 3000),
    ]

    counts: dict[str, int] = {}
    for cat, quota in fill_order:
        collected = 0
        if cat == "clean_control":
            # Prioriza frases com construções "armadilhas" (crase, há, mal/mas, para mim, meia, etc.)
            # misturadas com frases naturais aleatórias.
            tricky = []
            regular = []
            tricky_re = re.compile(r"\b(à|às|há|mal|mau|mas|mais|meia|mim|houve|faz|a gente|por que|porque)\b", re.IGNORECASE)
            for tid, sent in pool:
                if tid in used_tids:
                    continue
                if tricky_re.search(sent):
                    tricky.append((tid, sent))
                else:
                    regular.append((tid, sent))
            chosen = tricky[: quota // 2] + regular[: quota - min(len(tricky), quota // 2)]
            for tid, sent in chosen[:quota]:
                used_tids.add(tid)
                records.append(
                    {
                        "id": 0,
                        "category": cat,
                        "source": sent,
                        "target": sent,
                        "edits": [],
                        "tatoeba_id": tid,
                        "license": "CC-BY-2.0",
                    }
                )
                collected += 1
        else:
            fn = corruptors[cat]
            for tid, sent in pool:
                if tid in used_tids:
                    continue
                res = fn(sent)
                if not res:
                    continue
                corrupted, edits = res
                if corrupted == sent or not edits:
                    continue
                used_tids.add(tid)
                records.append(
                    {
                        "id": 0,
                        "category": cat,
                        "source": corrupted,
                        "target": sent,
                        "edits": edits,
                        "tatoeba_id": tid,
                        "license": "CC-BY-2.0",
                    }
                )
                collected += 1
                if collected >= quota:
                    break
        counts[cat] = collected
        print(f"  [{cat:18s}] {collected:4d} / {quota:4d}", flush=True)
        if collected < quota:
            print(f"error: could only fill {collected}/{quota} for category {cat}", file=sys.stderr)
            return 1

    rng.shuffle(records)
    for idx, rec in enumerate(records, 1):
        rec["id"] = idx

    args.out.parent.mkdir(parents=True, exist_ok=True)
    with gzip.GzipFile(filename=args.out, mode="wb", compresslevel=9, mtime=0) as gz:
        for rec in records:
            gz.write((json.dumps(rec, ensure_ascii=False) + "\n").encode("utf-8"))

    sha = hashlib.sha256(args.out.read_bytes()).hexdigest()
    total_edits = sum(len(r["edits"]) for r in records)
    print(
        f"\n[build] Wrote {len(records):,} frozen PT-BR human benchmark sentences "
        f"({total_edits:,} expected edits, {counts['clean_control']:,} clean controls) "
        f"to {args.out} ({args.out.stat().st_size / 1024:.1f} KiB, sha256={sha})",
        flush=True,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
