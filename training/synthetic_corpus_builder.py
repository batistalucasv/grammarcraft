#!/usr/bin/env python3
"""Clean-room specialized PT-BR & EN synthetic GEC corpus builder for GrammarCraft.

Streams permissive open corpora (e.g. HuggingFace `wikimedia/wikipedia` CC-BY-SA-4.0,
or a local clean text file) and generates realistic grammatical, orthographic, and
punctuation errors with GECToR edit-tag alignments (`$START`, `$KEEP`, `$DELETE`,
`$APPEND_*`, `$REPLACE_*`, `$TRANSFORM_CASE_*`).

Open scientific references:
- Omelianchuk et al. (2020), "GECToR - Grammatical Error Correction: Tag, Not Rewrite" (ACL BEA 2020).
- Stahlberg & Kumar (2021), "Synthetic Data Generation for Grammatical Error Correction with
  Tagged Corruption Models" (ACL BEA 2021).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
import re
import unicodedata
from collections import Counter
from pathlib import Path
from typing import Iterable

ALLOWED_SPDX = {
    "CC0-1.0",
    "MIT",
    "Apache-2.0",
    "CC-BY-2.0",
    "CC-BY-3.0",
    "CC-BY-4.0",
    "CC-BY-SA-3.0",
    "CC-BY-SA-4.0",
    "MIT OR Apache-2.0",
    "MULTI-PERMISSIVE",
}

TOKEN_RE = re.compile(r"[A-Za-zÀ-ÖØ-öø-ÿ0-9]+(?:'[A-Za-zÀ-ÖØ-öø-ÿ]+)?|[^\sA-Za-zÀ-ÖØ-öø-ÿ0-9]")
SENT_SPLIT_RE = re.compile(r"(?<=[.!?])\s+")

# PT-BR clean-room grammatical corruption maps (clean -> corrupted)
PT_HOMOPHONES: dict[str, list[str]] = {
    "mais": ["mas"],
    "mas": ["mais"],
    "há": ["a", "ah"],
    "a": ["há", "à"],
    "à": ["a"],
    "às": ["as"],
    "mau": ["mal"],
    "mal": ["mau"],
    "onde": ["aonde"],
    "aonde": ["onde"],
    "tem": ["têm"],
    "têm": ["tem"],
    "vem": ["vêm"],
    "vêm": ["vem"],
    "traz": ["trás"],
    "trás": ["traz"],
    "senão": ["se não"],
    "porque": ["por que"],
    "por que": ["porque"],
    "porquê": ["porque"],
    "por quê": ["porque"],
    "este": ["esse"],
    "sobre": ["sob"],
    "sob": ["sobre"],
    "comprimento": ["cumprimento"],
    "cumprimento": ["comprimento"],
    "descrição": ["discrição"],
    "sessão": ["seção", "cessão"],
    "seção": ["sessão"],
    "viagem": ["viajem"],
    "acento": ["assento"],
    "concerto": ["conserto"],
    "conserto": ["concerto"],
}

PT_PHRASE_CORRUPTIONS: list[tuple[str, str, str]] = [
    ("a gente", "agente", "homophone"),
    ("o que", "oque", "spacing"),
    ("de repente", "derrepente", "spacing"),
    ("com certeza", "concerteza", "spacing"),
    ("a partir", "apartir", "spacing"),
    ("por isso", "porisso", "spacing"),
    ("de novo", "denovo", "spacing"),
    ("por favor", "porfavor", "spacing"),
    ("embaixo", "em baixo", "spacing"),
    ("através", "atravez", "homophone"),
    ("a partir de", "à partir de", "crasis"),
    ("a fim de", "afim de", "homophone"),
    ("entre mim e", "entre eu e", "pronoun_case"),
    ("em vez de", "ao invés de", "regencia"),
    # 1st & 2nd person conversational & work/corporate PT-BR (v3)
    ("eu preciso", "eu precisa", "verbal_agreement"),
    ("eu quero", "eu quer", "verbal_agreement"),
    ("eu posso", "eu pode", "verbal_agreement"),
    ("eu tenho", "eu tem", "verbal_agreement"),
    ("eu estou", "eu está", "verbal_agreement"),
    ("eu vou", "eu vai", "verbal_agreement"),
    ("eu fiz", "eu fez", "verbal_agreement"),
    ("eu fui", "eu foi", "verbal_agreement"),
    ("você pode", "você podem", "verbal_agreement"),
    ("você precisa", "você precisam", "verbal_agreement"),
    ("você tem", "você têm", "verbal_agreement"),
    ("a gente vai", "a gente vamos", "verbal_agreement"),
    ("a gente precisa", "a gente precisamos", "verbal_agreement"),
    ("a gente pode", "a gente podemos", "verbal_agreement"),
    ("nós vamos", "nós vai", "verbal_agreement"),
    ("nós somos", "nós é", "verbal_agreement"),
    ("nós estamos", "nós está", "verbal_agreement"),
    ("nós temos", "nós tem", "verbal_agreement"),
    ("nós podemos", "nós pode", "verbal_agreement"),
    ("nós precisamos", "nós precisa", "verbal_agreement"),
    ("nós fizemos", "nós fez", "verbal_agreement"),
    ("nós fomos", "nós foi", "verbal_agreement"),
    ("eles foram", "eles foi", "verbal_agreement"),
    ("eles estão", "eles está", "verbal_agreement"),
    ("eles têm", "eles tem", "verbal_agreement"),
    ("elas foram", "elas foi", "verbal_agreement"),
    ("as pessoas", "as pessoa", "nominal_agreement"),
    ("os dados", "os dado", "nominal_agreement"),
    ("os projetos", "os projeto", "nominal_agreement"),
    ("os resultados", "os resultado", "nominal_agreement"),
    ("à reunião", "a reunião", "crasis"),
    ("à tarde", "a tarde", "crasis"),
    ("à noite", "a noite", "crasis"),
    ("à medida que", "a medida que", "crasis"),
    ("às vezes", "as vezes", "crasis"),
    ("assistir ao", "assistir o", "regencia"),
    ("chegar ao", "chegar no", "regencia"),
    ("chegar à", "chegar na", "regencia"),
    ("obedecer ao", "obedecer o", "regencia"),
    ("houve muitos", "houveram muitos", "existential"),
    ("faz dois anos", "fazem dois anos", "existential"),
    ("para eu fazer", "para mim fazer", "pronoun_case"),
    ("para eu ver", "para mim ver", "pronoun_case"),
    ("para eu ir", "para mim ir", "pronoun_case"),
    ("para eu poder", "para mim poder", "pronoun_case"),
    ("para eu ler", "para mim ler", "pronoun_case"),
    ("para eu falar", "para mim falar", "pronoun_case"),
    ("para eu entregar", "para mim entregar", "pronoun_case"),
    ("para eu revisar", "para mim revisar", "pronoun_case"),
    ("portanto,", "portanto", "punctuation"),
    ("no entanto,", "no entanto", "punctuation"),
    ("além disso,", "além disso", "punctuation"),
    ("entretanto,", "entretanto", "punctuation"),
    ("contudo,", "contudo", "punctuation"),
]

PT_PREPOSITIONS = {"de", "do", "da", "dos", "das", "em", "no", "na", "para", "por", "com", "a", "ao", "à"}

# Productive PT-BR morphological/syntactic tables (v2)
PT_PLURAL_DETS: dict[str, str] = {
    "os": "o", "as": "a", "uns": "um", "umas": "uma",
    "estes": "este", "estas": "esta", "esses": "esse", "essas": "essa",
    "aqueles": "aquele", "aquelas": "aquela",
    "meus": "meu", "minhas": "minha", "seus": "seu", "suas": "sua",
    "nossos": "nosso", "nossas": "nossa",
    "muitos": "muito", "muitas": "muita", "alguns": "algum", "algumas": "alguma",
    "todos": "todo", "todas": "toda", "vários": "vário", "várias": "vária",
    "outros": "outro", "outras": "outra", "diversos": "diverso", "diversas": "diversa",
    "dois": "dois", "três": "três", "quatro": "quatro", "cinco": "cinco",
}

PT_VERBAL_AGREEMENT_MAP: dict[str, str] = {
    "são": "é", "estão": "está", "foram": "foi", "têm": "tem", "vêm": "vem",
    "fazem": "faz", "podem": "pode", "devem": "deve", "dizem": "diz",
    "querem": "quer", "sabem": "sabe", "vão": "vai", "eram": "era",
    "tinham": "tinha", "estavam": "estava", "haviam": "havia",
    "seriam": "seria", "poderiam": "poderia", "deveriam": "deveria",
    "fizeram": "fez", "disseram": "disse", "tiveram": "teve",
    "estiveram": "esteve", "puderam": "pôde", "deram": "deu",
    "possuem": "possui", "incluem": "inclui", "permitem": "permite",
    "existem": "existe", "ocorrem": "ocorre", "apresentam": "apresenta",
    "representam": "representa", "mostram": "mostra", "indicam": "indica",
    "utilizam": "utiliza", "mantêm": "mantém", "contêm": "contém",
    # Existential / impersonal singular -> common plural error
    "houve": "houveram", "havia": "haviam",
}

PT_CRASIS_REMOVE: dict[str, str] = {
    "à": "a", "às": "as", "àquele": "aquele", "àquela": "aquela",
    "àqueles": "aqueles", "àquelas": "aquelas", "àquilo": "aquilo",
}

PT_FORBIDDEN_CRASIS_NEXT = {
    "partir", "fazer", "ser", "ter", "ir", "ver", "dar", "dizer", "falar",
    "ele", "eles", "ela", "elas", "este", "esse", "isto", "isso", "um", "uma",
    "todo", "todos", "cada", "qualquer", "prazo", "pé", "cavalo", "bordo",
    "respeito", "favor", "fim", "ponto", "tempo", "cabo", "rigor", "nível",
}

PT_CONTRACTION_SPLITS: dict[str, list[str]] = {
    "ao": ["no", "o"],
    "aos": ["nos", "os"],
    "pelo": ["por"],
    "pela": ["por"],
    "pelos": ["por"],
    "pelas": ["por"],
    "nesse": ["neste"],
    "nessa": ["nesta"],
    "neste": ["nesse"],
    "nesta": ["nessa"],
    "naquele": ["nesse"],
    "naquela": ["nessa"],
}

PT_A_GENTE_TO_1PL: dict[str, str] = {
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
    "era": "éramos",
    "faz": "fazemos",
    "diz": "dizemos",
    "deve": "devemos",
    "consegue": "conseguimos",
    "gosta": "gostamos",
    "trabalha": "trabalhamos",
    "mora": "moramos",
    "volta": "voltamos",
    "é": "somos",
}

PT_MEIA_FEM_ADJS: set[str] = {
    "cansada", "nervosa", "preocupada", "estranha", "confusa", "louca", "doida", "maluca",
    "chateada", "assustada", "tonta", "perdida", "doente", "ocupada", "atrasada", "surpresa",
    "triste", "calada", "parada", "aberta", "fechada", "tímida", "bêbada", "enjoada",
    "desconfiada", "indecisa", "irritada", "pálida", "desanimada", "empolgada", "acordada",
}

PT_NON_INFINITIVE_OR_R_NOUNS: set[str] = {
    "melhor", "maior", "menor", "pior", "lugar", "mar", "par", "cor", "flor", "dor", "amor",
    "calor", "valor", "favor", "setor", "autor", "professor", "diretor", "senhor", "computador",
    "servidor", "motor", "interior", "exterior", "superior", "inferior", "anterior", "posterior",
    "mulher", "colher", "talher", "prazer", "dever", "poder", "ser", "lazer",
}

PT_HARD_SPELLING_MAP: dict[str, str] = {
    "exceção": "excessão", "analisar": "analizar", "analisou": "analizou", "analisando": "analizando",
    "paralisar": "paralizar", "pesquisar": "pesquizar", "pesquisa": "pesquiza",
    "precisar": "precizar", "precisa": "preciza", "preciso": "precizo", "precisamos": "precizamos",
    "avisar": "avizar", "avisei": "avizei", "avisou": "avizou",
    "utilizar": "utilisar", "realizar": "realisar", "organizar": "organisar",
    "beneficente": "beneficiente", "privilégio": "previlégio", "adivinhar": "advinhar",
    "empecilho": "impecilho", "reivindicar": "reinvindicar", "jeito": "geito",
    "mexer": "mecher", "mexeu": "mecheu", "enxergar": "enchergar",
    "atrasado": "atrazado", "atrasada": "atrazada", "atraso": "atrazo",
    "através": "atravez", "talvez": "talves", "vezes": "veses",
    "fazer": "faser", "dizer": "diser", "trazer": "traser",
    "certeza": "certesa", "natureza": "naturesa", "beleza": "belesa", "tristeza": "tristesa",
    "empresa": "empreza", "empresas": "emprezas", "surpresa": "surpreza", "despesa": "despeza",
    "consciência": "conciencia", "adolescente": "adolecente", "piscina": "picina",
    "nascer": "nacer", "crescer": "creçer", "descer": "deçer",
    "esquecer": "esquesser", "esqueci": "esquessi", "amanhecer": "amanhesser",
    "acontecer": "acontesser", "parecer": "paresser", "conhecer": "conhesser",
    "oferecer": "oferesser", "merecer": "meresser", "aparecer": "aparesser",
    "necessário": "nessesário", "necessidade": "nessesidade", "sucesso": "susesso",
    "processo": "prosesso", "acesso": "asesso", "professor": "profesor", "professora": "profesora",
    "passado": "pasado", "passar": "pasar", "pessoa": "pesoa", "pessoas": "pesoas",
    "assunto": "asunto", "assinatura": "asinatura", "assinar": "asinar",
    "conseguir": "consegir", "conseguiu": "consegui",
}

# EN clean-room grammatical corruption maps (clean -> corrupted)
EN_HOMOPHONES: dict[str, list[str]] = {
    "their": ["there", "they're"],
    "there": ["their"],
    "they're": ["their", "there"],
    "its": ["it's"],
    "it's": ["its"],
    "your": ["you're"],
    "you're": ["your"],
    "then": ["than"],
    "than": ["then"],
    "affect": ["effect"],
    "effect": ["affect"],
    "lose": ["loose"],
    "loose": ["lose"],
    "to": ["too"],
    "too": ["to"],
    "who's": ["whose"],
    "whose": ["who's"],
    "accept": ["except"],
    "except": ["accept"],
    "whether": ["weather"],
    "principal": ["principle"],
    "principle": ["principal"],
}

EN_PHRASE_CORRUPTIONS: list[tuple[str, str, str]] = [
    ("this is", "this are", "agreement"),
    ("these are", "these is", "agreement"),
    ("there are", "there is", "agreement"),
    ("he goes", "he go", "agreement"),
    ("she goes", "she go", "agreement"),
    ("he has", "he have", "agreement"),
    ("she has", "she have", "agreement"),
    ("it has", "it have", "agreement"),
    ("they are", "they is", "agreement"),
    ("they were", "they was", "agreement"),
    ("we were", "we was", "agreement"),
    ("was written", "was write", "tense"),
    ("were written", "were write", "tense"),
    ("was taken", "was take", "tense"),
    ("has been", "have been", "agreement"),
    ("have been", "has been", "agreement"),
    ("did not go", "did not went", "tense"),
    ("does not have", "do not have", "agreement"),
    ("could have", "could of", "homophone"),
    ("should have", "should of", "homophone"),
    ("would have", "would of", "homophone"),
    ("a lot", "alot", "spacing"),
    ("in fact", "infact", "spacing"),
    ("each other", "eachother", "spacing"),
]

EN_ARTICLES = {"a": "an", "an": "a"}
EN_PREPOSITIONS = ["in", "on", "at", "to", "for", "with", "of", "by", "from"]

QWERTY_NEIGHBORS = {
    "a": "sqw", "b": "vgn", "c": "xdfv", "d": "serfcx", "e": "wsdr",
    "f": "drtgvc", "g": "ftyhbv", "h": "gyujnb", "i": "ujko", "j": "huikmn",
    "k": "jiolm", "l": "kop", "m": "njk", "n": "bhjm", "o": "iklp",
    "p": "ol", "q": "wa", "r": "edft", "s": "awedxz", "t": "rfgy",
    "u": "yhji", "v": "cfgb", "w": "qase", "x": "zsdc", "y": "tghu", "z": "asx",
}


def validate_license(spdx: str) -> None:
    upper = spdx.upper()
    if any(bad in upper for bad in ("-NC", "GPL", "LGPL", "AGPL")) or spdx not in ALLOWED_SPDX:
        allowed = ", ".join(sorted(ALLOWED_SPDX))
        raise SystemExit(f"License `{spdx}` rejected for commercial clean-room corpus. Allowed: {allowed}")


def tokenize(text: str) -> list[str]:
    return TOKEN_RE.findall(text)


def detokenize(tokens: list[str]) -> str:
    out: list[str] = []
    no_space_before = {".", ",", ";", ":", "!", "?", ")", "]", "}", "%"}
    no_space_after = {"(", "[", "{"}
    for tok in tokens:
        if not out:
            out.append(tok)
        elif tok in no_space_before or out[-1].lstrip() in no_space_after:
            out.append(tok)
        else:
            out.append(" " + tok)
    return "".join(out)


def assign_split(clean_text: str) -> str:
    digest = hashlib.sha256(clean_text.encode("utf-8")).digest()
    bucket = int.from_bytes(digest[:2], "big") % 100
    if bucket < 85:
        return "train"
    if bucket < 95:
        return "dev"
    return "frozen_test"


def strip_accents(word: str) -> str:
    nfd = unicodedata.normalize("NFD", word)
    return "".join(ch for ch in nfd if unicodedata.category(ch) != "Mn")


def match_case(source: str, target: str) -> str:
    if source.isupper() and len(source) > 1:
        return target.upper()
    if source[:1].isupper():
        return target[:1].upper() + target[1:]
    return target


PT_CRASIS_PAIRS: list[tuple[str, str]] = [
    ("a", "à"),
    ("as", "às"),
    ("aquele", "àquele"),
    ("aquela", "àquela"),
    ("aqueles", "àqueles"),
    ("aquelas", "àquelas"),
    ("aquilo", "àquilo"),
]


def infer_transform_tag(src_tok: str, tgt_tok: str) -> str | None:
    """Maps a substitution to a deterministic GECToR g-transformation matching `crates/rules/src/edit_tags.rs`."""
    if not src_tok or not tgt_tok:
        return None
    if src_tok.lower() == tgt_tok.lower():
        if tgt_tok == src_tok.lower():
            return "$TRANSFORM_CASE_LOWER"
        if tgt_tok == src_tok.upper():
            return "$TRANSFORM_CASE_UPPER"
        if tgt_tok[:1].isupper() and tgt_tok[1:] == src_tok[1:].lower():
            return "$TRANSFORM_CASE_CAPITAL"
        return None
    if not (src_tok.isalpha() and tgt_tok.isalpha()):
        return None

    s_low, t_low = src_tok.lower(), tgt_tok.lower()
    for plain, crasis in PT_CRASIS_PAIRS:
        if s_low == plain and t_low == crasis and tgt_tok == match_case(src_tok, crasis):
            return "$TRANSFORM_PT_ADD_CRASIS"
        if s_low == crasis and t_low == plain and tgt_tok == match_case(src_tok, plain):
            return "$TRANSFORM_PT_DROP_CRASIS"

    # Exact suffix transforms (exact case match required to preserve Rust 1:1 invertibility)
    if tgt_tok == src_tok + "s":
        return "$TRANSFORM_SUFFIX_ADD_S"
    if len(src_tok) > 1 and src_tok == tgt_tok + "s":
        return "$TRANSFORM_SUFFIX_DROP_S"
    if tgt_tok == src_tok + "es":
        return "$TRANSFORM_SUFFIX_ADD_ES"
    if len(src_tok) > 2 and src_tok == tgt_tok + "es":
        return "$TRANSFORM_SUFFIX_DROP_ES"
    if tgt_tok == src_tok + "m":
        return "$TRANSFORM_PT_ADD_M"
    if len(src_tok) > 1 and src_tok == tgt_tok + "m":
        return "$TRANSFORM_PT_DROP_M"

    # PT-BR morphological transforms (case-preserving)
    if s_low.endswith("ão") and len(s_low) > 2 and t_low == s_low[:-2] + "ões" and tgt_tok == match_case(src_tok, t_low):
        return "$TRANSFORM_PT_PLURAL_AO"
    if s_low.endswith("ões") and len(s_low) > 3 and t_low == s_low[:-3] + "ão" and tgt_tok == match_case(src_tok, t_low):
        return "$TRANSFORM_PT_SINGULAR_AO"
    for frm, to in (("al", "ais"), ("el", "eis"), ("ol", "ois"), ("ul", "uis")):
        if s_low.endswith(frm) and len(s_low) > 2 and t_low == s_low[:-2] + to and tgt_tok == match_case(src_tok, t_low):
            return "$TRANSFORM_PT_PLURAL_L"
    for frm, to in (("ou", "aram"), ("eu", "eram"), ("iu", "iram")):
        if s_low.endswith(frm) and len(s_low) > 3 and t_low == s_low[:-2] + to and tgt_tok == match_case(src_tok, t_low):
            return "$TRANSFORM_PT_VERB_3PL"
    return None


def extract_single_pass_tags(src_tokens: list[str], tgt_tokens: list[str]) -> list[str]:
    """Extracts GECToR `$START`-prefixed tags matching `crates/rules/src/edit_tags.rs`."""
    m, n = len(src_tokens), len(tgt_tokens)
    dp = [[0] * (n + 1) for _ in range(m + 1)]
    for i in range(m - 1, -1, -1):
        for j in range(n - 1, -1, -1):
            if src_tokens[i] == tgt_tokens[j]:
                dp[i][j] = 1 + dp[i + 1][j + 1]
            else:
                dp[i][j] = max(dp[i + 1][j], dp[i][j + 1])

    tags = ["$KEEP"] * (m + 1)
    i = j = 0
    while i < m or j < n:
        if i < m and j < n and src_tokens[i] == tgt_tokens[j]:
            i += 1
            j += 1
        elif i < m and j < n and dp[i + 1][j + 1] >= dp[i + 1][j] and dp[i + 1][j + 1] >= dp[i][j + 1]:
            src_tok, tgt_tok = src_tokens[i], tgt_tokens[j]
            tr = infer_transform_tag(src_tok, tgt_tok)
            tags[i + 1] = tr if tr is not None else f"$REPLACE_{tgt_tok}"
            i += 1
            j += 1
        elif i < m and (j == n or dp[i + 1][j] >= dp[i][j + 1]):
            tags[i + 1] = "$DELETE"
            i += 1
        else:
            # Insertion attaches to preceding slot (`i`, where 0 is `$START`).
            if tags[i] == "$KEEP":
                tags[i] = f"$APPEND_{tgt_tokens[j]}"
            j += 1
    return tags


def corrupt_typo(word: str, rng: random.Random) -> str | None:
    if len(word) < 4 or not word.isalpha():
        return None
    mode = rng.choice(["swap", "drop", "neighbor"])
    idx = rng.randrange(1, len(word) - 1)
    if mode == "swap" and word[idx] != word[idx - 1]:
        chars = list(word)
        chars[idx - 1], chars[idx] = chars[idx], chars[idx - 1]
        return "".join(chars)
    if mode == "drop":
        return word[:idx] + word[idx + 1 :]
    low = word[idx].lower()
    if low in QWERTY_NEIGHBORS:
        rep = rng.choice(QWERTY_NEIGHBORS[low])
        if word[idx].isupper():
            rep = rep.upper()
        return word[:idx] + rep + word[idx + 1 :]
    return None


def singularize_pt_noun(word: str) -> str | None:
    low = word.lower()
    if len(low) < 4 or not low.isalpha() or not low.endswith("s"):
        return None
    if low in {"mais", "pais", "país", "após", "atrás", "lápis", "ônibus", "vírus", "tênis", "meses"}:
        return None
    if low.endswith("ões") and len(low) > 4:
        return match_case(word, low[:-3] + "ão")
    if low.endswith("ães") and len(low) > 4:
        return match_case(word, low[:-3] + "ão")
    if low.endswith("ais") and len(low) > 4:
        return match_case(word, low[:-2] + "l")
    if low.endswith("eis") and len(low) > 4:
        return match_case(word, low[:-2] + "l")
    if low.endswith(("res", "zes")) and len(low) > 4:
        return match_case(word, low[:-2])
    if low.endswith("s") and not low.endswith("ss"):
        return match_case(word, low[:-1])
    return None


def corrupt_pt_nominal_agreement(tokens: list[str], rng: random.Random) -> bool:
    candidates: list[tuple[int, str]] = []
    for i in range(len(tokens) - 1):
        det_low = tokens[i].lower()
        if det_low not in PT_PLURAL_DETS:
            continue
        nxt = tokens[i + 1]
        sing = singularize_pt_noun(nxt)
        if sing and sing != nxt:
            candidates.append((i + 1, sing))
        if PT_PLURAL_DETS[det_low] != det_low and nxt.lower().endswith("s") and len(nxt) >= 4:
            candidates.append((i, match_case(tokens[i], PT_PLURAL_DETS[det_low])))
    if not candidates:
        return False
    idx, rep = rng.choice(candidates)
    tokens[idx] = rep
    return True


def corrupt_pt_verbal_agreement(tokens: list[str], rng: random.Random) -> bool:
    candidates: list[tuple[int, str]] = []
    for i, tok in enumerate(tokens):
        low = tok.lower()
        if low in PT_VERBAL_AGREEMENT_MAP:
            candidates.append((i, match_case(tok, PT_VERBAL_AGREEMENT_MAP[low])))
            continue
        if len(low) >= 6 and low.isalpha():
            if low.endswith("aram"):
                candidates.append((i, match_case(tok, low[:-4] + "ou")))
            elif low.endswith("eram"):
                candidates.append((i, match_case(tok, low[:-4] + "eu")))
            elif low.endswith("iram"):
                candidates.append((i, match_case(tok, low[:-4] + "iu")))
            elif low.endswith("avam"):
                candidates.append((i, match_case(tok, low[:-1])))
            elif low.endswith("iam"):
                candidates.append((i, match_case(tok, low[:-1])))
            elif i > 0 and tokens[i - 1].lower() == "nós" and low.endswith("amos"):
                candidates.append((i, match_case(tok, low[:-3])))
            elif i > 0 and tokens[i - 1].lower() == "nós" and low.endswith(("emos", "imos")):
                candidates.append((i, match_case(tok, low[:-3])))
            elif i > 0 and tokens[i - 1].lower() == "eu" and low.endswith("o") and len(low) >= 5:
                candidates.append((i, match_case(tok, low[:-1] + "a")))
            elif i > 0 and tokens[i - 1].lower() == "você" and low.endswith(("a", "e")) and len(low) >= 4:
                candidates.append((i, match_case(tok, low + "m")))
    if not candidates:
        return False
    idx, rep = rng.choice(candidates)
    tokens[idx] = rep
    return True


def corrupt_pt_crasis(tokens: list[str], rng: random.Random) -> bool:
    # 1. Remove legitimate crasis (à -> a, às -> as, àquele -> aquele).
    remove_cands = [i for i, t in enumerate(tokens) if t.lower() in PT_CRASIS_REMOVE]
    # 2. Inject forbidden crasis before infinitives/masculine words (a fazer -> à fazer).
    inject_cands = []
    for i in range(len(tokens) - 1):
        if tokens[i].lower() == "a":
            nxt = tokens[i + 1].lower()
            if nxt in PT_FORBIDDEN_CRASIS_NEXT or (len(nxt) >= 4 and nxt.endswith(("ar", "er", "ir")) and nxt.isalpha()):
                inject_cands.append(i)
    if remove_cands and (not inject_cands or rng.random() < 0.72):
        idx = rng.choice(remove_cands)
        tokens[idx] = match_case(tokens[idx], PT_CRASIS_REMOVE[tokens[idx].lower()])
        return True
    if inject_cands:
        idx = rng.choice(inject_cands)
        tokens[idx] = match_case(tokens[idx], "à")
        return True
    return False


def apply_tags_tokens(src_tokens: list[str], tags: list[str]) -> list[str]:
    """Applies GECToR tags in Python matching `crates/rules/src/edit_tags.rs::apply_edit_pass`."""
    out: list[str] = []
    if tags and tags[0].startswith("$APPEND_"):
        out.append(tags[0][len("$APPEND_") :])
    for idx, src_tok in enumerate(src_tokens):
        tag = tags[idx + 1] if idx + 1 < len(tags) else "$KEEP"
        if tag == "$KEEP":
            out.append(src_tok)
        elif tag == "$DELETE":
            continue
        elif tag.startswith("$REPLACE_"):
            out.append(tag[len("$REPLACE_") :])
        elif tag.startswith("$APPEND_"):
            out.append(src_tok)
            out.append(tag[len("$APPEND_") :])
        elif tag == "$TRANSFORM_CASE_LOWER":
            out.append(src_tok.lower())
        elif tag == "$TRANSFORM_CASE_UPPER":
            out.append(src_tok.upper())
        elif tag == "$TRANSFORM_CASE_CAPITAL":
            out.append(src_tok[:1].upper() + src_tok[1:].lower())
        elif tag == "$TRANSFORM_SUFFIX_ADD_S":
            out.append(src_tok + "s")
        elif tag == "$TRANSFORM_SUFFIX_DROP_S" and src_tok.endswith("s"):
            out.append(src_tok[:-1])
        elif tag == "$TRANSFORM_SUFFIX_ADD_ES":
            out.append(src_tok + "es")
        elif tag == "$TRANSFORM_SUFFIX_DROP_ES" and src_tok.endswith("es"):
            out.append(src_tok[:-2])
        elif tag == "$TRANSFORM_PT_ADD_M":
            out.append(src_tok + "m")
        elif tag == "$TRANSFORM_PT_DROP_M" and src_tok.endswith("m"):
            out.append(src_tok[:-1])
        elif tag == "$TRANSFORM_PT_ADD_CRASIS":
            done = False
            for plain, crasis in PT_CRASIS_PAIRS:
                if src_tok.lower() == plain:
                    out.append(match_case(src_tok, crasis))
                    done = True
                    break
            if not done:
                out.append(src_tok)
        elif tag == "$TRANSFORM_PT_DROP_CRASIS":
            done = False
            for plain, crasis in PT_CRASIS_PAIRS:
                if src_tok.lower() == crasis:
                    out.append(match_case(src_tok, plain))
                    done = True
                    break
            if not done:
                out.append(src_tok)
        elif tag == "$TRANSFORM_PT_PLURAL_AO" and src_tok.lower().endswith("ão"):
            out.append(match_case(src_tok, src_tok.lower()[:-2] + "ões"))
        elif tag == "$TRANSFORM_PT_SINGULAR_AO" and src_tok.lower().endswith("ões"):
            out.append(match_case(src_tok, src_tok.lower()[:-3] + "ão"))
        elif tag == "$TRANSFORM_PT_PLURAL_L":
            low = src_tok.lower()
            replaced = False
            for frm, to in (("al", "ais"), ("el", "eis"), ("ol", "ois"), ("ul", "uis")):
                if low.endswith(frm):
                    out.append(match_case(src_tok, low[:-2] + to))
                    replaced = True
                    break
            if not replaced:
                out.append(src_tok)
        elif tag == "$TRANSFORM_PT_VERB_3PL":
            low = src_tok.lower()
            replaced = False
            for frm, to in (("ou", "aram"), ("eu", "eram"), ("iu", "iram")):
                if low.endswith(frm) and len(low) >= 5:
                    out.append(match_case(src_tok, low[:-2] + to))
                    replaced = True
                    break
            if not replaced:
                out.append(src_tok)
        else:
            out.append(src_tok)
    return out


def extract_multi_pass_tags(
    src_tokens: list[str], tgt_tokens: list[str], max_passes: int = 2
) -> list[tuple[list[str], list[str]]]:
    """Extracts up to `max_passes` iterative GECToR passes so 1->2 token splits (e.g. `apartir` -> `a partir`) are fully aligned."""
    passes: list[tuple[list[str], list[str]]] = []
    cur = list(src_tokens)
    for _ in range(max(1, max_passes)):
        tags = extract_single_pass_tags(cur, tgt_tokens)
        if all(t == "$KEEP" for t in tags):
            break
        passes.append((cur, tags))
        nxt = apply_tags_tokens(cur, tags)
        if nxt == tgt_tokens or nxt == cur:
            break
        cur = nxt
    return passes


def corrupt_pt_pronouns_regency(tokens: list[str], rng: random.Random) -> bool:
    candidates: list[tuple[int, str]] = []
    for i in range(len(tokens) - 2):
        w0, w1, w2 = tokens[i].lower(), tokens[i + 1].lower(), tokens[i + 2].lower()
        if w0 in ("para", "pra") and w1 == "eu" and w2.isalpha() and len(w2) >= 4:
            if w2.endswith(("ar", "er", "ir")) and w2 not in PT_NON_INFINITIVE_OR_R_NOUNS:
                candidates.append((i + 1, match_case(tokens[i + 1], "mim")))
        if w0 == "a" and w1 == "gente" and w2 in PT_A_GENTE_TO_1PL:
            candidates.append((i + 2, match_case(tokens[i + 2], PT_A_GENTE_TO_1PL[w2])))
        if w0 == "entre" and w1 == "mim" and w2 == "e":
            candidates.append((i + 1, match_case(tokens[i + 1], "eu")))
    for i in range(len(tokens) - 1):
        w0, w1 = tokens[i].lower(), tokens[i + 1].lower()
        if w0 == "meio" and w1 in PT_MEIA_FEM_ADJS:
            candidates.append((i, match_case(tokens[i], "meia")))
    if not candidates:
        return False
    idx, rep = rng.choice(candidates)
    tokens[idx] = rep
    return True


def corrupt_pt_hard_spelling(tokens: list[str], rng: random.Random) -> bool:
    candidates: list[tuple[int, str]] = []
    for i, tok in enumerate(tokens):
        low = tok.lower()
        if low in PT_HARD_SPELLING_MAP:
            candidates.append((i, match_case(tok, PT_HARD_SPELLING_MAP[low])))
            continue
        if len(low) >= 6 and tok.isalpha() and tok.islower():
            if "mp" in low:
                candidates.append((i, low.replace("mp", "np", 1)))
            elif "mb" in low:
                candidates.append((i, low.replace("mb", "nb", 1)))
    if not candidates:
        return False
    idx, rep = rng.choice(candidates)
    tokens[idx] = rep
    return True


def corrupt_pt_regencia_contraction(tokens: list[str], rng: random.Random) -> bool:
    idxs = [i for i, t in enumerate(tokens) if t.lower() in PT_CONTRACTION_SPLITS]
    if not idxs:
        return False
    idx = rng.choice(idxs)
    rep = rng.choice(PT_CONTRACTION_SPLITS[tokens[idx].lower()])
    tokens[idx] = match_case(tokens[idx], rep)
    return True


def corrupt_sentence(clean: str, lang: str, rng: random.Random, max_ops: int = 2) -> tuple[str, list[str]]:
    is_pt = lang.lower().startswith("pt")
    text = clean
    kinds: list[str] = []

    # 1. Try phrase-level grammatical corruption first (high linguistic signal).
    phrases = PT_PHRASE_CORRUPTIONS if is_pt else EN_PHRASE_CORRUPTIONS
    def _phrase_pattern(phrase: str) -> str:
        end = r"\b" if phrase[-1].isalnum() else r"(?=\s|$)"
        return rf"\b{re.escape(phrase)}{end}"

    matching = [p for p in phrases if re.search(_phrase_pattern(p[0]), text, flags=re.IGNORECASE)]
    if matching and rng.random() < 0.80:
        src_p, bad_p, kind = rng.choice(matching)
        def _rep(m: re.Match[str]) -> str:
            return match_case(m.group(0), bad_p)
        new_text = re.sub(_phrase_pattern(src_p), _rep, text, count=1, flags=re.IGNORECASE)
        if new_text != text:
            text = new_text
            kinds.append(kind)

    tokens = tokenize(text)
    if len(tokens) < 4:
        return text, kinds

    ops_left = max(0, max_ops - len(kinds))
    for _ in range(ops_left):
        if is_pt:
            op = rng.choices(
                [
                    "pt_verbal",
                    "pt_nominal",
                    "pt_crasis",
                    "pt_pronouns",
                    "pt_hard_spelling",
                    "pt_regencia",
                    "homophone",
                    "accent_or_article",
                    "prep",
                    "typo",
                    "dup",
                    "case",
                    "punct",
                    "drop_func",
                ],
                weights=[14, 13, 12, 12, 9, 7, 10, 10, 5, 10, 2, 1, 1, 2],
                k=1,
            )[0]
        else:
            op = rng.choices(
                ["homophone", "accent_or_article", "prep", "typo", "dup", "case", "punct", "drop_func"],
                weights=[24, 22, 16, 14, 7, 6, 5, 6],
                k=1,
            )[0]

        if op == "pt_verbal":
            if corrupt_pt_verbal_agreement(tokens, rng):
                kinds.append("verbal_agreement")
                continue
        if op == "pt_nominal":
            if corrupt_pt_nominal_agreement(tokens, rng):
                kinds.append("nominal_agreement")
                continue
        if op == "pt_crasis":
            if corrupt_pt_crasis(tokens, rng):
                kinds.append("crasis")
                continue
        if op == "pt_pronouns":
            if corrupt_pt_pronouns_regency(tokens, rng):
                kinds.append("pronoun_case")
                continue
        if op == "pt_hard_spelling":
            if corrupt_pt_hard_spelling(tokens, rng):
                kinds.append("hard_spelling")
                continue
        if op == "pt_regencia":
            if corrupt_pt_regencia_contraction(tokens, rng):
                kinds.append("regencia")
                continue

        if op == "homophone":
            table = PT_HOMOPHONES if is_pt else EN_HOMOPHONES
            idxs = [i for i, t in enumerate(tokens) if t.lower() in table]
            if idxs:
                idx = rng.choice(idxs)
                rep = rng.choice(table[tokens[idx].lower()])
                tokens[idx] = match_case(tokens[idx], rep)
                kinds.append("homophone")
                continue

        if op == "accent_or_article":
            if is_pt:
                idxs = [i for i, t in enumerate(tokens) if t.isalpha() and strip_accents(t) != t]
                if idxs:
                    idx = rng.choice(idxs)
                    tokens[idx] = strip_accents(tokens[idx])
                    kinds.append("accent")
                    continue
            else:
                idxs = [i for i, t in enumerate(tokens) if t.lower() in EN_ARTICLES]
                if idxs:
                    idx = rng.choice(idxs)
                    tokens[idx] = match_case(tokens[idx], EN_ARTICLES[tokens[idx].lower()])
                    kinds.append("article")
                    continue

        if op == "prep":
            preps = PT_PREPOSITIONS if is_pt else set(EN_PREPOSITIONS)
            idxs = [i for i, t in enumerate(tokens) if t.lower() in preps]
            if idxs:
                idx = rng.choice(idxs)
                choices = [p for p in preps if p != tokens[idx].lower()]
                if choices:
                    tokens[idx] = match_case(tokens[idx], rng.choice(choices))
                    kinds.append("preposition")
                    continue

        if op == "typo":
            idxs = [i for i, t in enumerate(tokens) if len(t) >= 4 and t.isalpha()]
            if idxs:
                idx = rng.choice(idxs)
                bad = corrupt_typo(tokens[idx], rng)
                if bad and bad != tokens[idx]:
                    tokens[idx] = bad
                    kinds.append("typo")
                    continue

        if op == "dup":
            idxs = [i for i, t in enumerate(tokens) if t.isalpha() and len(t) >= 2]
            if idxs:
                idx = rng.choice(idxs)
                tokens.insert(idx + 1, tokens[idx].lower())
                kinds.append("duplication")
                continue

        if op == "case" and tokens[0][:1].isupper():
            tokens[0] = tokens[0][:1].lower() + tokens[0][1:]
            kinds.append("casing")
            continue

        if op == "punct" and tokens[-1] in {".", "!", "?"}:
            tokens.pop()
            kinds.append("punctuation")
            continue

        if op == "drop_func":
            func_words = {"o", "a", "os", "as", "um", "uma", "de", "que"} if is_pt else {"the", "a", "an", "to", "of", "in"}
            idxs = [i for i, t in enumerate(tokens) if 0 < i < len(tokens) - 1 and t.lower() in func_words]
            if idxs:
                tokens.pop(rng.choice(idxs))
                kinds.append("missing_function_word")
                continue

    return detokenize(tokens), kinds


def iter_clean_sentences_from_text(
    lines: Iterable[str],
    max_sentences: int,
    min_chars: int = 18,
    max_chars: int = 280,
    min_tokens: int = 4,
    max_tokens: int = 56,
) -> Iterable[str]:
    emitted = 0
    for block in lines:
        block = re.sub(r"\s+", " ", block).strip()
        if not block:
            continue
        for sent in SENT_SPLIT_RE.split(block):
            sent = sent.strip()
            if not (min_chars <= len(sent) <= max_chars):
                continue
            if not sent[0].isupper() or sent[-1] not in ".!?":
                continue
            if any(ch in sent for ch in ("|", "{", "}", "[", "]", "==", "http://", "https://")):
                continue
            toks = tokenize(sent)
            if not (min_tokens <= len(toks) <= max_tokens):
                continue
            yield sent
            emitted += 1
            if emitted >= max_sentences:
                return


def stream_wikipedia_sentences(lang: str, max_sentences: int) -> Iterable[str]:
    try:
        from datasets import load_dataset
    except ImportError as exc:
        raise SystemExit(
            "Install `datasets` to stream Wikipedia CC-BY-SA-4.0: pip install datasets\n"
            f"Missing dependency: {exc}"
        ) from exc

    wiki_cfg = "20231101.pt" if lang.lower().startswith("pt") else "20231101.en"
    ds = load_dataset("wikimedia/wikipedia", wiki_cfg, split="train", streaming=True)

    def _paragraphs() -> Iterable[str]:
        for row in ds:
            text = str(row.get("text", ""))
            for para in text.splitlines():
                para = para.strip()
                if len(para) >= 40:
                    yield para

    yield from iter_clean_sentences_from_text(_paragraphs(), max_sentences)


def build_dataset(args: argparse.Namespace) -> None:
    validate_license(args.license)
    rng = random.Random(args.seed)

    if args.input:
        with Path(args.input).open("r", encoding="utf-8") as fh:
            clean_iter = list(
                iter_clean_sentences_from_text(
                    fh,
                    args.max_sentences,
                    min_chars=args.min_chars,
                    max_chars=args.max_chars,
                    min_tokens=args.min_tokens,
                    max_tokens=args.max_tokens,
                )
            )
    else:
        clean_iter = list(stream_wikipedia_sentences(args.lang, args.max_sentences))

    if not clean_iter:
        raise SystemExit("No valid clean sentences extracted from source corpus.")

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    split_counts: Counter[str] = Counter()
    error_counts: Counter[str] = Counter()
    total_rows = 0

    with out_path.open("w", encoding="utf-8") as out_fh:
        for idx, clean in enumerate(clean_iter):
            split = assign_split(clean)
            tgt_tokens = tokenize(clean)

            # Clean $KEEP sample (precision preservation)
            if rng.random() < args.clean_keep_ratio:
                row = {
                    "id": f"{args.lang}-{idx}-keep",
                    "lang": args.lang,
                    "split": split,
                    "license": args.license,
                    "src": clean,
                    "tgt": clean,
                    "tokens": tgt_tokens,
                    "tags": ["$KEEP"] * (len(tgt_tokens) + 1),
                    "error_kinds": [],
                }
                out_fh.write(json.dumps(row, ensure_ascii=False) + "\n")
                split_counts[split] += 1
                error_counts["clean_keep"] += 1
                total_rows += 1

            for v in range(args.variants):
                corrupted, kinds = corrupt_sentence(clean, args.lang, rng, max_ops=args.max_errors)
                if not kinds or corrupted == clean:
                    continue
                src_tokens = tokenize(corrupted)
                if not src_tokens:
                    continue
                passes = extract_multi_pass_tags(src_tokens, tgt_tokens, max_passes=args.iterative_passes)
                for p_idx, (p_tokens, tags) in enumerate(passes):
                    p_src = corrupted if p_idx == 0 else detokenize(p_tokens)
                    row = {
                        "id": f"{args.lang}-{idx}-v{v}" if p_idx == 0 else f"{args.lang}-{idx}-v{v}-p{p_idx + 1}",
                        "lang": args.lang,
                        "split": split,
                        "license": args.license,
                        "src": p_src,
                        "tgt": clean,
                        "tokens": p_tokens,
                        "tags": tags,
                        "error_kinds": kinds,
                    }
                    out_fh.write(json.dumps(row, ensure_ascii=False) + "\n")
                    split_counts[split] += 1
                    total_rows += 1
                for k in kinds:
                    error_counts[k] += 1

            if (idx + 1) % 50000 == 0:
                print(
                    f"[builder] processed {idx + 1}/{len(clean_iter)} clean sentences (rows={total_rows})",
                    flush=True,
                )

    summary = {
        "lang": args.lang,
        "license": args.license,
        "clean_sentences": len(clean_iter),
        "total_rows": total_rows,
        "splits": dict(split_counts),
        "error_distribution": dict(error_counts.most_common()),
        "output": str(out_path),
    }
    print(json.dumps(summary, indent=2, ensure_ascii=False))


def parse_args() -> argparse.Namespace:
    p = argparse.ArgumentParser(description="GrammarCraft specialized PT-BR / EN synthetic GEC corpus builder")
    p.add_argument("--lang", required=True, choices=["pt-BR", "en-US"], help="Target specialist language")
    p.add_argument("--out", required=True, help="Output JSONL path")
    p.add_argument("--input", default=None, help="Optional local clean text file (if omitted, streams Wikipedia CC-BY-SA-4.0)")
    p.add_argument("--license", default="CC-BY-SA-4.0", help="SPDX license of input corpus")
    p.add_argument("--max-sentences", type=int, default=100_000, help="Maximum clean sentences to sample")
    p.add_argument("--variants", type=int, default=2, help="Corrupted variants per clean sentence")
    p.add_argument("--max-errors", type=int, default=2, help="Maximum synthetic errors per variant")
    p.add_argument("--iterative-passes", type=int, default=2, help="Max alignment passes for 1->2 token splits (default: 2)")
    p.add_argument("--clean-keep-ratio", type=float, default=0.15, help="Fraction of clean $KEEP sentences")
    p.add_argument("--min-chars", type=int, default=18, help="Minimum sentence length in characters")
    p.add_argument("--max-chars", type=int, default=280, help="Maximum sentence length in characters")
    p.add_argument("--min-tokens", type=int, default=4, help="Minimum sentence length in tokens")
    p.add_argument("--max-tokens", type=int, default=56, help="Maximum sentence length in tokens")
    p.add_argument("--seed", type=int, default=20261201, help="Deterministic RNG seed")
    return p.parse_args()


if __name__ == "__main__":
    build_dataset(parse_args())
