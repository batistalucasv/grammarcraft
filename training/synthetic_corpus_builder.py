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
    "CC-BY-4.0",
    "CC-BY-SA-4.0",
    "MIT OR Apache-2.0",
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
    "porquê": ["porque"],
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
    ("de repente", "derepente", "spacing"),
    ("por favor", "porfavor", "spacing"),
    ("a partir de", "há partir de", "homophone"),
    ("em vez de", "ao invés de", "regencia"),
    ("nós vamos", "nós vai", "verbal_agreement"),
    ("nós somos", "nós é", "verbal_agreement"),
    ("nós estamos", "nós está", "verbal_agreement"),
    ("nós temos", "nós tem", "verbal_agreement"),
    ("nós fizemos", "nós fez", "verbal_agreement"),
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
    ("para mim fazer", "para eu fazer", "pronoun_case"),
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
        elif tok in no_space_before or out[-1] in no_space_after:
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
            if src_tok.lower() == tgt_tok.lower():
                if tgt_tok == src_tok.lower():
                    tags[i + 1] = "$TRANSFORM_CASE_LOWER"
                elif tgt_tok == src_tok.upper():
                    tags[i + 1] = "$TRANSFORM_CASE_UPPER"
                elif tgt_tok[:1].isupper() and tgt_tok[1:] == src_tok[1:].lower():
                    tags[i + 1] = "$TRANSFORM_CASE_CAPITAL"
                else:
                    tags[i + 1] = f"$REPLACE_{tgt_tok}"
            else:
                tags[i + 1] = f"$REPLACE_{tgt_tok}"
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
    matching = [p for p in phrases if re.search(rf"\b{re.escape(p[0])}\b", text, flags=re.IGNORECASE)]
    if matching and rng.random() < 0.80:
        src_p, bad_p, kind = rng.choice(matching)
        def _rep(m: re.Match[str]) -> str:
            return match_case(m.group(0), bad_p)
        new_text = re.sub(rf"\b{re.escape(src_p)}\b", _rep, text, count=1, flags=re.IGNORECASE)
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
                weights=[17, 16, 13, 10, 12, 10, 7, 6, 3, 2, 2, 2],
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


def iter_clean_sentences_from_text(lines: Iterable[str], max_sentences: int) -> Iterable[str]:
    emitted = 0
    for block in lines:
        block = re.sub(r"\s+", " ", block).strip()
        if not block:
            continue
        for sent in SENT_SPLIT_RE.split(block):
            sent = sent.strip()
            if not (35 <= len(sent) <= 220):
                continue
            if not sent[0].isupper() or sent[-1] not in ".!?":
                continue
            if any(ch in sent for ch in ("|", "{", "}", "[", "]", "==", "http://", "https://")):
                continue
            toks = tokenize(sent)
            if not (7 <= len(toks) <= 42):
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
            clean_iter = list(iter_clean_sentences_from_text(fh, args.max_sentences))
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
                tags = extract_single_pass_tags(src_tokens, tgt_tokens)
                row = {
                    "id": f"{args.lang}-{idx}-v{v}",
                    "lang": args.lang,
                    "split": split,
                    "license": args.license,
                    "src": corrupted,
                    "tgt": clean,
                    "tokens": src_tokens,
                    "tags": tags,
                    "error_kinds": kinds,
                }
                out_fh.write(json.dumps(row, ensure_ascii=False) + "\n")
                split_counts[split] += 1
                for k in kinds:
                    error_counts[k] += 1
                total_rows += 1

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
    p.add_argument("--clean-keep-ratio", type=float, default=0.15, help="Fraction of clean $KEEP sentences")
    p.add_argument("--seed", type=int, default=20261201, help="Deterministic RNG seed")
    return p.parse_args()


if __name__ == "__main__":
    build_dataset(parse_args())
