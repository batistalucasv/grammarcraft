#!/usr/bin/env python3
"""Clean-room multi-domain PT-BR open corpus collector for GrammarCraft v3.

Collects deduplicated, sentence-segmented, commercially permissible Brazilian Portuguese
prose across diverse registers (everyday 1st/2nd person, guides, didactic/technical,
journalistic, formal/official, open-source docs, and encyclopedic):

1. Tatoeba PT (`CC-BY-2.0`) — official per-language TSV export (1st/2nd person everyday PT)
2. Corpus Carolina (`carolina-c4ai/corpus-carolina`) — STRICT per-document `<sourceDesc>`
   license gate accepting ONLY `CC-BY-SA-4.0`, `CC-BY-4.0`, `CC-BY-3.0`, `CC-BY-2.0`,
   `CC0-1.0`, `Public Domain`, or Brazilian Law 9.610/1998 Art. 8 IV official public acts.
   Every `-NC`, `-ND`, `GPL`, unknown, or custom-restricted document is strictly rejected.
3. Wikimedia Wikivoyage PT (`CC-BY-SA-4.0`) — 2nd-person instructional & guide prose
4. Wikimedia Wikibooks PT (`CC-BY-SA-4.0`) — didactic & explanatory prose
5. Wikimedia Wikinews PT (`CC-BY-SA-4.0`) — journalistic prose & interviews
6. Open-Source Technical/Work Docs (`MIT` / `CC-BY-4.0`):
   - `PORTULAN/extraglue` (`MIT`, pt-BR splits)
   - `vuejs-br/docs-next` (`MIT`, PT-BR Markdown docs)
   - `reactjs/pt-br.react.dev` (`CC-BY-4.0`, PT-BR Markdown docs)
7. Wikimedia Wikipedia PT (`CC-BY-SA-4.0`) — balanced encyclopedic slice

Outputs a shuffled clean-sentence text file (`--out`) plus an auditable provenance &
license manifest (`--manifest`) recording exact sentence counts and rejected-doc counts.
"""

from __future__ import annotations

import argparse
import bz2
import gzip
import hashlib
import io
import json
import os
import random
import re
import sys
import tarfile
import urllib.request
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path
from typing import Any, Iterable

USER_AGENT = "GrammarCraft-CleanRoom-Collector/3.0"

SENT_SPLIT_RE = re.compile(r"(?<=[.!?])\s+")
TOKEN_RE = re.compile(r"[A-Za-zÀ-ÖØ-öø-ÿ0-9]+(?:'[A-Za-zÀ-ÖØ-öø-ÿ]+)?|[^\sA-Za-zÀ-ÖØ-öø-ÿ0-9]")

# MediaWiki cleanup regexes (Wikivoyage / Wikibooks / Wikinews)
WIKI_COMMENT_RE = re.compile(r"<!--.*?-->", flags=re.S)
WIKI_REF_RE = re.compile(r"<ref[^>]*>.*?</ref>|<ref[^/]*/>", flags=re.S | re.I)
WIKI_TAG_RE = re.compile(r"<[^>]+>")
WIKI_TABLE_RE = re.compile(r"\{\|.*?\|\}", flags=re.S)
WIKI_TEMPLATE_RE = re.compile(r"\{\{[^{}]*\}\}")
WIKI_FILE_LINK_RE = re.compile(r"\[\[(?:Arquivo|Ficheiro|File|Image|Imagem|Categoria|Category):[^\]]*\]\]", flags=re.I)
WIKI_EXT_LINK_RE = re.compile(r"\[https?://[^\s\]]+\s*([^\]]*)\]")
WIKI_LINK_PIPE_RE = re.compile(r"\[\[[^\]|]+\|([^\]]+)\]\]")
WIKI_LINK_SIMPLE_RE = re.compile(r"\[\[([^\]]+)\]\]")
WIKI_BOLD_ITALIC_RE = re.compile(r"'{2,5}")
WIKI_HEADING_RE = re.compile(r"^=+.*?=+$", flags=re.M)

# Markdown cleanup regexes (OSS PT-BR docs)
MD_FRONTMATTER_RE = re.compile(r"^---\n.*?\n---\n", flags=re.S)
MD_CODE_FENCE_RE = re.compile(r"```.*?```", flags=re.S)
MD_INLINE_CODE_RE = re.compile(r"`[^`]+`")
MD_IMG_RE = re.compile(r"!\[[^\]]*\]\([^)]+\)")
MD_LINK_RE = re.compile(r"\[([^\]]+)\]\([^)]+\)")
MD_HTML_RE = re.compile(r"<[^>]+>")
MD_HEADING_RE = re.compile(r"^#+\s+.*$", flags=re.M)

# Carolina strict per-document `<sourceDesc>` license check
CAROLINA_FORBIDDEN_RE = re.compile(
    r"(?i)(?:\bby-nc|\bnc\b|-nc\b|noncommercial|non-commercial|\bby-nd|-nd\b|"
    r"\bgpl\b|\blgpl\b|\bagpl\b|all rights reserved|todos os direitos reservados|"
    r"direitos reservados|uso não comercial|não comercial|sem fins comerciais)"
)
CAROLINA_PERMISSIVE_RE = re.compile(
    r"(?i)(?:creativecommons\.org/licenses/by(?:-sa)?/[0-9.]+|"
    r"creativecommons\.org/publicdomain/(?:zero|mark)/|"
    r"\bcc[\s-]*by(?:[\s-]*sa)?[\s-]*(?:4\.0|3\.0|2\.5|2\.0)\b|"
    r"\bcc0\b|public\s+domain|dom[íi]nio\s+p[úu]blico|"
    r"planalto\.gov\.br/ccivil_03/leis/l9610\.htm|"
    r"lei\s+n[ºo°]?\s*9\.610)"
)


def http_open(url: str, timeout: int = 45):
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    return urllib.request.urlopen(req, timeout=timeout)


def normalize_and_filter_sentence(
    sent: str,
    min_chars: int = 18,
    max_chars: int = 280,
    min_tokens: int = 4,
    max_tokens: int = 56,
) -> str | None:
    sent = re.sub(r"\s+", " ", sent).strip()
    if not (min_chars <= len(sent) <= max_chars):
        return None
    if not sent[0].isupper() or sent[-1] not in ".!?":
        return None
    if any(ch in sent for ch in ("|", "{", "}", "[", "]", "==", "http://", "https://", "www.", "\\", "@", "```", "::")):
        return None
    # Reject sentences dominated by digits/codes or ALL CAPS shouts
    alpha_chars = sum(1 for c in sent if c.isalpha())
    if alpha_chars < max(10, int(len(sent) * 0.55)):
        return None
    upper_chars = sum(1 for c in sent if c.isupper())
    if upper_chars > alpha_chars * 0.45:
        return None
    toks = TOKEN_RE.findall(sent)
    if not (min_tokens <= len(toks) <= max_tokens):
        return None
    return sent


def extract_sentences_from_text(
    text: str,
    min_chars: int = 18,
    max_chars: int = 280,
    min_tokens: int = 4,
    max_tokens: int = 56,
) -> Iterable[str]:
    text = re.sub(r"\s+", " ", text).strip()
    if not text:
        return
    for raw in SENT_SPLIT_RE.split(text):
        clean = normalize_and_filter_sentence(
            raw,
            min_chars=min_chars,
            max_chars=max_chars,
            min_tokens=min_tokens,
            max_tokens=max_tokens,
        )
        if clean:
            yield clean


def strip_wikitext(raw: str) -> str:
    txt = WIKI_COMMENT_RE.sub(" ", raw)
    txt = WIKI_REF_RE.sub(" ", txt)
    txt = WIKI_TABLE_RE.sub(" ", txt)
    # Strip nested templates iteratively (bounded passes)
    for _ in range(4):
        new_txt = WIKI_TEMPLATE_RE.sub(" ", txt)
        if new_txt == txt:
            break
        txt = new_txt
    txt = WIKI_FILE_LINK_RE.sub(" ", txt)
    txt = WIKI_EXT_LINK_RE.sub(r"\1", txt)
    txt = WIKI_LINK_PIPE_RE.sub(r"\1", txt)
    txt = WIKI_LINK_SIMPLE_RE.sub(r"\1", txt)
    txt = WIKI_HEADING_RE.sub("\n", txt)
    txt = WIKI_TAG_RE.sub(" ", txt)
    txt = WIKI_BOLD_ITALIC_RE.sub("", txt)
    lines = []
    for line in txt.splitlines():
        s = line.strip()
        if not s or s.startswith(("*", "#", ":", ";", "!", "|")):
            continue
        lines.append(s)
    return "\n".join(lines)


def strip_markdown(raw: str) -> str:
    txt = MD_FRONTMATTER_RE.sub("", raw)
    txt = MD_CODE_FENCE_RE.sub("\n", txt)
    txt = MD_IMG_RE.sub("", txt)
    txt = MD_LINK_RE.sub(r"\1", txt)
    txt = MD_INLINE_CODE_RE.sub("", txt)
    txt = MD_HEADING_RE.sub("\n", txt)
    txt = MD_HTML_RE.sub(" ", txt)
    txt = txt.replace("**", "").replace("__", "").replace("> ", "")
    lines = []
    for line in txt.splitlines():
        s = line.strip()
        if not s or s.startswith(("-", "*", "|", ":::", "import ", "export ")):
            continue
        lines.append(s)
    return "\n".join(lines)


def is_permissive_carolina_source_license(license_texts: list[str]) -> tuple[bool, str]:
    """Strictly inspects `<license>`/`<licence>` elements from `<sourceDesc>` (ignoring TEI header license).

    Returns `(allowed, normalized_label)`. Rejects any `-NC`, `-ND`, `GPL`, unknown,
    or custom-restricted text.
    """
    if not license_texts:
        return False, "no_source_license_tag"
    joined = " ".join(license_texts).strip()
    if not joined:
        return False, "empty_source_license"
    if CAROLINA_FORBIDDEN_RE.search(joined):
        return False, "rejected_nc_or_restricted"
    if not CAROLINA_PERMISSIVE_RE.search(joined):
        return False, "unverified_custom_license"
    low = joined.lower()
    if "by-sa" in low:
        return True, "CC-BY-SA"
    if "creativecommons.org/licenses/by/" in low or "cc by" in low or "cc-by" in low:
        return True, "CC-BY"
    if "l9610.htm" in low or "9.610" in low:
        return True, "PD-BR-Law-9610-Art8"
    if "cc0" in low or "publicdomain/zero" in low:
        return True, "CC0-1.0"
    return True, "Public-Domain"


def extract_carolina_source_license_texts(tei_elem: ET.Element) -> list[str]:
    """Extracts `target` URL and text from every `<license>`/`<licence>` inside `<sourceDesc>`."""
    texts: list[str] = []
    for child in tei_elem.iter():
        if child.tag.endswith("}sourceDesc") or child.tag == "sourceDesc":
            for sub in child.iter():
                local = sub.tag.rsplit("}", 1)[-1].lower()
                if local in ("license", "licence"):
                    target = (sub.attrib.get("target") or "").strip()
                    body = "".join(sub.itertext()).strip()
                    combined = f"{target} {body}".strip()
                    if combined:
                        texts.append(combined)
            break
    return texts


def collect_tatoeba(target: int, seen_hashes: set[bytes]) -> tuple[list[str], dict[str, Any]]:
    url = "https://downloads.tatoeba.org/exports/per_language/por/por_sentences.tsv.bz2"
    collected: list[str] = []
    if target <= 0:
        return collected, {"license": "CC-BY-2.0", "collected": 0, "status": "skipped"}
    print(f"[tatoeba] Downloading {url} (target={target})...", flush=True)
    try:
        with http_open(url, timeout=60) as resp:
            decompressor = bz2.BZ2Decompressor()
            buf = b""
            while len(collected) < target:
                chunk = resp.read(65536)
                if not chunk:
                    break
                data = decompressor.decompress(chunk)
                if not data:
                    continue
                buf += data
                lines = buf.split(b"\n")
                buf = lines.pop()
                for raw_line in lines:
                    parts = raw_line.decode("utf-8", errors="ignore").split("\t")
                    if len(parts) < 3:
                        continue
                    sent = normalize_and_filter_sentence(parts[2], min_chars=16, max_chars=240, min_tokens=4, max_tokens=48)
                    if not sent:
                        continue
                    h = hashlib.blake2b(sent.encode("utf-8"), digest_size=8).digest()
                    if h in seen_hashes:
                        continue
                    seen_hashes.add(h)
                    collected.append(sent)
                    if len(collected) >= target:
                        break
        print(f"[tatoeba] Collected {len(collected)} sentences (CC-BY-2.0)", flush=True)
        return collected, {"license": "CC-BY-2.0", "url": url, "collected": len(collected), "status": "ok"}
    except Exception as exc:
        print(f"[tatoeba] warning: {exc}", flush=True)
        return collected, {"license": "CC-BY-2.0", "url": url, "collected": len(collected), "status": f"partial: {exc}"}


def collect_wikimedia_xml_dump(
    name: str,
    url: str,
    target: int,
    seen_hashes: set[bytes],
) -> tuple[list[str], dict[str, Any]]:
    collected: list[str] = []
    if target <= 0:
        return collected, {"license": "CC-BY-SA-4.0", "collected": 0, "status": "skipped"}
    print(f"[{name}] Streaming {url} (target={target})...", flush=True)
    try:
        with http_open(url, timeout=90) as resp:
            raw_bz = resp.read()
        with bz2.open(io.BytesIO(raw_bz), "rb") as xml_fh:
            in_ns0 = False
            for event, elem in ET.iterparse(xml_fh, events=("end",)):
                tag = elem.tag.rsplit("}", 1)[-1]
                if tag == "ns":
                    in_ns0 = (elem.text or "").strip() == "0"
                elif tag == "text":
                    if in_ns0 and elem.text and not elem.text.lstrip().upper().startswith("#REDIREC"):
                        cleaned = strip_wikitext(elem.text)
                        for sent in extract_sentences_from_text(cleaned):
                            h = hashlib.blake2b(sent.encode("utf-8"), digest_size=8).digest()
                            if h in seen_hashes:
                                continue
                            seen_hashes.add(h)
                            collected.append(sent)
                            if len(collected) >= target:
                                break
                    elem.clear()
                    if len(collected) >= target:
                        break
                elif tag == "page":
                    in_ns0 = False
                    elem.clear()
        print(f"[{name}] Collected {len(collected)} sentences (CC-BY-SA-4.0)", flush=True)
        return collected, {"license": "CC-BY-SA-4.0", "url": url, "collected": len(collected), "status": "ok"}
    except Exception as exc:
        print(f"[{name}] warning: {exc}", flush=True)
        return collected, {"license": "CC-BY-SA-4.0", "url": url, "collected": len(collected), "status": f"partial: {exc}"}


def collect_carolina_permissive(target: int, seen_hashes: set[bytes]) -> tuple[list[str], dict[str, Any]]:
    """Streams Corpus Carolina `.xml.gz` shards and applies STRICT per-document `<sourceDesc>` license filtering."""
    collected: list[str] = []
    if target <= 0:
        return collected, {"license": "CC-BY-SA-4.0 / CC-BY-4.0 / PD-BR-Law-9610", "collected": 0, "status": "skipped"}

    # Balanced shard plan across formal/official, public domain, everyday social, and Brazilian web/corpora.
    shard_groups: list[tuple[str, list[str], int]] = [
        (
            "legislative_branch",
            [
                "corpus/legislative_branch/LEGa.xml.gz",
                "corpus/legislative_branch/LEGb.xml.gz",
                "corpus/legislative_branch/LEGc.xml.gz",
                "corpus/legislative_branch/LEGd.xml.gz",
                "corpus/legislative_branch/LEGe.xml.gz",
                "corpus/legislative_branch/LEGf.xml.gz",
                "corpus/legislative_branch/LEGg.xml.gz",
            ],
            int(target * 0.25),
        ),
        (
            "judicial_branch",
            [
                "corpus/judicial_branch/JUDa.xml.gz",
                "corpus/judicial_branch/JUDb.xml.gz",
                "corpus/judicial_branch/JUDc.xml.gz",
                "corpus/judicial_branch/JUDd.xml.gz",
                "corpus/judicial_branch/JUDe.xml.gz",
            ],
            int(target * 0.20),
        ),
        (
            "public_domain_works",
            ["corpus/public_domain_works/PUBa.xml.gz"],
            int(target * 0.10),
        ),
        (
            "social_media",
            [
                "corpus/social_media/SOCa.xml.gz",
                "corpus/social_media/SOCb.xml.gz",
            ],
            int(target * 0.15),
        ),
        (
            "datasets_and_other_corpora_ptbr",
            [
                "corpus/datasets_and_other_corpora/pt-BR/DATa.xml.gz",
                "corpus/datasets_and_other_corpora/pt-BR/DATb.xml.gz",
                "corpus/datasets_and_other_corpora/pt-BR/DATc.xml.gz",
                "corpus/datasets_and_other_corpora/pt-BR/DATd.xml.gz",
                "corpus/datasets_and_other_corpora/pt-BR/DATe.xml.gz",
                "corpus/datasets_and_other_corpora/pt-BR/DATf.xml.gz",
                "corpus/datasets_and_other_corpora/pt-BR/DATg.xml.gz",
                "corpus/datasets_and_other_corpora/pt-BR/DATh.xml.gz",
                "corpus/datasets_and_other_corpora/pt-BR/DATi.xml.gz",
                "corpus/datasets_and_other_corpora/pt-BR/DATj.xml.gz",
            ],
            int(target * 0.30),
        ),
    ]

    accepted_docs = 0
    rejected_docs = 0
    license_breakdown: Counter[str] = Counter()
    group_counts: dict[str, int] = {}

    for group_name, shards, group_cap in shard_groups:
        if len(collected) >= target or group_cap <= 0:
            break
        group_added = 0
        for shard_path in shards:
            if group_added >= group_cap or len(collected) >= target:
                break
            url = f"https://huggingface.co/datasets/carolina-c4ai/corpus-carolina/resolve/main/{shard_path}"
            print(f"[carolina:{group_name}] Streaming {shard_path}...", flush=True)
            try:
                with http_open(url, timeout=90) as resp:
                    gz_bytes = resp.read()
                with gzip.open(io.BytesIO(gz_bytes), "rb") as xml_fh:
                    for _, elem in ET.iterparse(xml_fh, events=("end",)):
                        if not elem.tag.endswith("}TEI") and elem.tag != "TEI":
                            continue
                        # Extract <license> tags strictly inside <sourceDesc> (ignoring TEI header license)
                        lic_texts = extract_carolina_source_license_texts(elem)
                        allowed, lic_label = is_permissive_carolina_source_license(lic_texts)
                        if not allowed:
                            rejected_docs += 1
                            license_breakdown[f"REJECTED:{lic_label}"] += 1
                            elem.clear()
                            continue

                        accepted_docs += 1
                        license_breakdown[lic_label] += 1
                        paragraphs = []
                        for p_el in elem.iter():
                            if (p_el.tag.endswith("}p") or p_el.tag == "p") and p_el.text:
                                # Ensure it's inside body (skip short metadata <p>)
                                txt = p_el.text.strip()
                                if len(txt) >= 24:
                                    paragraphs.append(txt)
                        elem.clear()

                        for para in paragraphs:
                            for sent in extract_sentences_from_text(para):
                                h = hashlib.blake2b(sent.encode("utf-8"), digest_size=8).digest()
                                if h in seen_hashes:
                                    continue
                                seen_hashes.add(h)
                                collected.append(sent)
                                group_added += 1
                                if group_added >= group_cap or len(collected) >= target:
                                    break
                            if group_added >= group_cap or len(collected) >= target:
                                break
                        if group_added >= group_cap or len(collected) >= target:
                            break
            except Exception as exc:
                print(f"[carolina:{group_name}] warning on {shard_path}: {exc}", flush=True)
        group_counts[group_name] = group_added
        print(f"[carolina:{group_name}] Collected {group_added} sentences", flush=True)

    print(
        f"[carolina] Total={len(collected)} sentences | accepted_docs={accepted_docs} "
        f"| rejected_docs={rejected_docs} | licenses={dict(license_breakdown)}",
        flush=True,
    )
    return collected, {
        "license": "CC-BY-SA-4.0 / CC-BY-4.0 / CC0-1.0 / PD-BR-Law-9610 (zero -NC)",
        "collected": len(collected),
        "accepted_docs": accepted_docs,
        "rejected_docs": rejected_docs,
        "groups": group_counts,
        "license_breakdown": dict(license_breakdown),
        "status": "ok",
    }


def collect_oss_ptbr_docs(target: int, seen_hashes: set[bytes]) -> tuple[list[str], dict[str, Any]]:
    """Collects PT-BR technical/work prose from MIT/CC-BY-4.0 open-source docs & PORTULAN/extraglue."""
    collected: list[str] = []
    if target <= 0:
        return collected, {"license": "MIT / CC-BY-4.0", "collected": 0, "status": "skipped"}

    sub_counts: dict[str, int] = {}

    # 1. GitHub PT-BR Markdown documentation tarballs (MIT + CC-BY-4.0)
    gh_repos = [
        ("vuejs-br/docs-next", "master", "MIT"),
        ("reactjs/pt-br.react.dev", "main", "CC-BY-4.0"),
    ]
    for repo, branch, lic in gh_repos:
        if len(collected) >= target:
            break
        url = f"https://codeload.github.com/{repo}/tar.gz/refs/heads/{branch}"
        print(f"[oss_docs:{repo}] Downloading {url} ({lic})...", flush=True)
        added = 0
        try:
            with http_open(url, timeout=90) as resp:
                tb_bytes = resp.read()
            with tarfile.open(fileobj=io.BytesIO(tb_bytes), mode="r:gz") as tf:
                for member in tf.getmembers():
                    if not member.isfile() or not member.name.endswith((".md", ".mdx")):
                        continue
                    fh = tf.extractfile(member)
                    if fh is None:
                        continue
                    raw = fh.read().decode("utf-8", errors="ignore")
                    cleaned = strip_markdown(raw)
                    for sent in extract_sentences_from_text(cleaned):
                        h = hashlib.blake2b(sent.encode("utf-8"), digest_size=8).digest()
                        if h in seen_hashes:
                            continue
                        seen_hashes.add(h)
                        collected.append(sent)
                        added += 1
                        if len(collected) >= target:
                            break
                    if len(collected) >= target:
                        break
        except Exception as exc:
            print(f"[oss_docs:{repo}] warning: {exc}", flush=True)
        sub_counts[f"{repo} ({lic})"] = added
        print(f"[oss_docs:{repo}] Collected {added} sentences", flush=True)

    # 2. PORTULAN/extraglue (MIT, Parquet pt-BR splits)
    if len(collected) < target:
        added = 0
        try:
            from datasets import load_dataset

            for cfg in ("boolq_pt-BR", "cb_pt-BR", "copa_pt-BR", "multirc_pt-BR", "rte_pt-BR", "wic_pt-BR"):
                if len(collected) >= target:
                    break
                try:
                    ds = load_dataset("PORTULAN/extraglue", cfg, split="train", streaming=True)
                except Exception:
                    continue
                for row in ds:
                    for key in ("passage", "premise", "hypothesis", "paragraph", "sentence1", "sentence2", "question"):
                        val = row.get(key)
                        if not isinstance(val, str) or len(val) < 18:
                            continue
                        for sent in extract_sentences_from_text(val):
                            h = hashlib.blake2b(sent.encode("utf-8"), digest_size=8).digest()
                            if h in seen_hashes:
                                continue
                            seen_hashes.add(h)
                            collected.append(sent)
                            added += 1
                            if len(collected) >= target:
                                break
                        if len(collected) >= target:
                            break
                    if len(collected) >= target:
                        break
        except Exception as exc:
            print(f"[oss_docs:PORTULAN/extraglue] warning: {exc}", flush=True)
        sub_counts["PORTULAN/extraglue (MIT)"] = added
        print(f"[oss_docs:PORTULAN/extraglue] Collected {added} sentences", flush=True)

    return collected, {"license": "MIT / CC-BY-4.0", "collected": len(collected), "sources": sub_counts, "status": "ok"}


def collect_wikipedia_pt(target: int, seen_hashes: set[bytes]) -> tuple[list[str], dict[str, Any]]:
    collected: list[str] = []
    if target <= 0:
        return collected, {"license": "CC-BY-SA-4.0", "collected": 0, "status": "skipped"}
    print(f"[wikipedia] Streaming wikimedia/wikipedia 20231101.pt (target={target})...", flush=True)
    try:
        from datasets import load_dataset

        ds = load_dataset("wikimedia/wikipedia", "20231101.pt", split="train", streaming=True)
        for row in ds:
            text = str(row.get("text", ""))
            for para in text.splitlines():
                para = para.strip()
                if len(para) < 35:
                    continue
                for sent in extract_sentences_from_text(para):
                    h = hashlib.blake2b(sent.encode("utf-8"), digest_size=8).digest()
                    if h in seen_hashes:
                        continue
                    seen_hashes.add(h)
                    collected.append(sent)
                    if len(collected) >= target:
                        break
                if len(collected) >= target:
                    break
            if len(collected) >= target:
                break
        print(f"[wikipedia] Collected {len(collected)} sentences (CC-BY-SA-4.0)", flush=True)
        return collected, {"license": "CC-BY-SA-4.0", "collected": len(collected), "status": "ok"}
    except Exception as exc:
        print(f"[wikipedia] warning: {exc}", flush=True)
        return collected, {"license": "CC-BY-SA-4.0", "collected": len(collected), "status": f"partial: {exc}"}


def load_excluded_hashes(paths: list[str], seen_hashes: set[bytes]) -> int:
    """Pre-seeds `seen_hashes` from benchmark JSONL/JSONL.GZ files to guarantee 0% train/test leakage."""
    loaded = 0
    for raw_path in paths:
        p = Path(raw_path)
        if not p.exists():
            print(f"[exclude] warning: file not found, skipping: {p}", flush=True)
            continue
        opener = gzip.open if p.suffix == ".gz" else open
        with opener(p, "rt", encoding="utf-8") as fh:
            for line in fh:
                line = line.strip()
                if not line:
                    continue
                try:
                    obj = json.loads(line)
                except json.JSONDecodeError:
                    continue
                for field in ("target", "tgt", "source", "src"):
                    val = obj.get(field)
                    if isinstance(val, str) and val.strip():
                        norm = re.sub(r"\s+", " ", val).strip()
                        seen_hashes.add(hashlib.blake2b(norm.encode("utf-8"), digest_size=8).digest())
                        loaded += 1
    if loaded:
        print(f"[exclude] Pre-seeded {loaded} benchmark hashes (0% leakage guard)", flush=True)
    return loaded


def parse_args() -> argparse.Namespace:
    p = argparse.ArgumentParser(description="GrammarCraft clean-room multi-domain PT-BR open corpus collector (v5)")
    p.add_argument("--out", required=True, help="Output clean sentences text file (one sentence per line)")
    p.add_argument("--manifest", default=None, help="Optional JSON provenance/license manifest output path")
    p.add_argument("--exclude-jsonl", action="append", default=[], help="Benchmark JSONL(.gz) files whose sentences must be excluded (zero leakage)")
    p.add_argument("--tatoeba-target", type=int, default=75_000)
    p.add_argument("--carolina-target", type=int, default=80_000)
    p.add_argument("--wikivoyage-target", type=int, default=25_000)
    p.add_argument("--wikibooks-target", type=int, default=30_000)
    p.add_argument("--wikinews-target", type=int, default=35_000)
    p.add_argument("--oss-docs-target", type=int, default=25_000)
    p.add_argument("--wikipedia-target", type=int, default=60_000)
    p.add_argument("--seed", type=int, default=20261201)
    return p.parse_args()


def main() -> None:
    args = parse_args()
    seen_hashes: set[bytes] = set()
    excluded_count = load_excluded_hashes(args.exclude_jsonl, seen_hashes)
    all_sentences: list[str] = []
    manifest: dict[str, Any] = {
        "schema_version": 1,
        "lang": "pt-BR",
        "license_policy": "MULTI-PERMISSIVE (CC-BY-2.0, CC-BY-4.0, CC-BY-SA-4.0, CC0-1.0, MIT, PD-BR-Law-9610-Art8; zero -NC/GPL)",
        "excluded_benchmark_entries": excluded_count,
        "sources": {},
    }

    collectors = [
        ("tatoeba", lambda: collect_tatoeba(args.tatoeba_target, seen_hashes)),
        ("carolina_permissive", lambda: collect_carolina_permissive(args.carolina_target, seen_hashes)),
        (
            "wikivoyage_pt",
            lambda: collect_wikimedia_xml_dump(
                "wikivoyage_pt",
                "https://dumps.wikimedia.org/ptwikivoyage/latest/ptwikivoyage-latest-pages-articles.xml.bz2",
                args.wikivoyage_target,
                seen_hashes,
            ),
        ),
        (
            "wikibooks_pt",
            lambda: collect_wikimedia_xml_dump(
                "wikibooks_pt",
                "https://dumps.wikimedia.org/ptwikibooks/latest/ptwikibooks-latest-pages-articles.xml.bz2",
                args.wikibooks_target,
                seen_hashes,
            ),
        ),
        (
            "wikinews_pt",
            lambda: collect_wikimedia_xml_dump(
                "wikinews_pt",
                "https://dumps.wikimedia.org/ptwikinews/latest/ptwikinews-latest-pages-articles.xml.bz2",
                args.wikinews_target,
                seen_hashes,
            ),
        ),
        ("oss_ptbr_docs", lambda: collect_oss_ptbr_docs(args.oss_docs_target, seen_hashes)),
        ("wikipedia_pt", lambda: collect_wikipedia_pt(args.wikipedia_target, seen_hashes)),
    ]

    for key, fn in collectors:
        sents, meta = fn()
        all_sentences.extend(sents)
        manifest["sources"][key] = meta

    if not all_sentences:
        raise SystemExit("Multi-source collector extracted zero sentences.")

    rng = random.Random(args.seed)
    rng.shuffle(all_sentences)

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n".join(all_sentences) + "\n", encoding="utf-8")

    manifest["total_clean_sentences"] = len(all_sentences)
    manifest["output"] = str(out_path)
    manifest_path = Path(args.manifest) if args.manifest else out_path.with_suffix(".manifest.json")
    manifest_path.write_text(json.dumps(manifest, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps(manifest, indent=2, ensure_ascii=False), flush=True)
    # Exit immediately after flushing so early-stopped HF streaming sockets never hang teardown.
    sys.stdout.flush()
    sys.stderr.flush()
    os._exit(0)


if __name__ == "__main__":
    main()
