#!/usr/bin/env python3
"""Clean-room specialized PT-BR & EN GECToR Transformer -> ONNX INT8 trainer for GrammarCraft.

Supports fast batched GPU training (e.g. Google Colab T4/L4/A100), optional 6-layer
encoder truncation (for ~60-70 MB INT8 specialist bundles), top-K GECToR tag vocabulary
pruning (default 5,000 tags), Dev-only precision calibration (`keep_bias` + `min_error_prob`),
dynamic INT8 ONNX export (`opset 17`, `int32` inputs for pure-Rust `rten` 0.28 compatibility),
WordPiece `vocab.txt` + `gector_meta.json` bundle emission, and CPU latency benchmarking.

Open scientific references:
- Omelianchuk et al. (2020), "GECToR - Grammatical Error Correction: Tag, Not Rewrite" (ACL BEA 2020).
- Sanh et al. (2019), "DistilBERT, a distilled version of BERT: smaller, faster, cheaper and lighter".
- Jacob et al. (2018), "Quantization and Training of Neural Networks for Efficient Integer-Arithmetic-Only Inference".

Permissive WordPiece base encoders natively supported by Rust `WordPieceTokenizer` (all MIT / Apache-2.0):
- `neuralmind/bert-base-portuguese-cased` (MIT — PT-BR specialist; use `--truncate-layers 6` for ~65 MB INT8)
- `neuralmind/bert-large-portuguese-cased` (MIT — PT-BR teacher / full encoder)
- `distilbert-base-cased` (Apache-2.0 — EN specialist, 6 layers native, ~65 MB INT8)
- `distilbert-base-multilingual-cased` (Apache-2.0 — multilingual compact baseline)
- `google/electra-base-discriminator` (Apache-2.0 — EN/multilingual WordPiece discriminator)

Non-WordPiece permissive encoders (SentencePiece / BPE — e.g. `microsoft/mdeberta-v3-base`,
`xlm-roberta-base`) are tracked in `PERMISSIVE_ENCODERS` for license reference only and are
rejected fail-fast by `validate_wordpiece_encoder` because the pure-Rust runtime currently
consumes WordPiece `vocab.txt` (`##` continuations + `[CLS]`/`[SEP]`/`[UNK]`) only.
"""

from __future__ import annotations

import argparse
import difflib
import hashlib
import inspect
import json
import math
import os
import re
from collections import Counter
from dataclasses import dataclass
from pathlib import Path
from typing import Any

# WordPiece encoders natively compatible with GrammarCraft's pure-Rust
# `crates/engine/src/gector_onnx.rs::WordPieceTokenizer` (`vocab.txt` with `##`
# continuation prefixes and `[CLS]`/`[SEP]`/`[UNK]` special tokens).
WORDPIECE_ENCODERS: dict[str, str] = {
    "neuralmind/bert-base-portuguese-cased": "MIT",
    "neuralmind/bert-large-portuguese-cased": "MIT",
    "distilbert-base-cased": "Apache-2.0",
    "distilbert-base-multilingual-cased": "Apache-2.0",
    "google/electra-base-discriminator": "Apache-2.0",
}

# Full permissive (MIT / Apache-2.0) allowlist for provenance auditing.
# Non-WordPiece encoders (SentencePiece / BPE) are rejected upfront by
# `validate_wordpiece_encoder` before downloading weights or training.
PERMISSIVE_ENCODERS: dict[str, str] = {
    **WORDPIECE_ENCODERS,
    "microsoft/mdeberta-v3-base": "MIT",
    "xlm-roberta-base": "MIT",
}

_NON_WORDPIECE_PATTERNS: tuple[str, ...] = (
    "mdeberta",
    "deberta-v3",
    "deberta-v2",
    "deberta",
    "xlm-roberta",
    "xlm_roberta",
    "xlmroberta",
    "roberta",
    "camembert",
    "albert",
    "sentencepiece",
    "spiece",
    "bpe",
    "unigram",
    "gpt2",
    "gpt-",
    "bart",
    "mbart",
    "t5",
    "mt5",
    "llama",
    "mistral",
    "qwen",
)

_WORDPIECE_FAMILY_HINTS: tuple[str, ...] = ("bert", "distilbert", "electra")

_TOKEN_RE = re.compile(r"[A-Za-zÀ-ÖØ-öø-ÿ0-9]+(?:'[A-Za-zÀ-ÖØ-öø-ÿ]+)?|[^\sA-Za-zÀ-ÖØ-öø-ÿ0-9]")
_TOKEN_HYPHEN_RE = re.compile(
    r"[A-Za-zÀ-ÖØ-öø-ÿ0-9]+(?:[-'\u2019][A-Za-zÀ-ÖØ-öø-ÿ0-9]+)*|[^\sA-Za-zÀ-ÖØ-öø-ÿ0-9]"
)

_PT_CRASIS_PAIRS: tuple[tuple[str, str], ...] = (
    ("a", "à"),
    ("as", "às"),
    ("aquele", "àquele"),
    ("aquela", "àquela"),
    ("aqueles", "àqueles"),
    ("aquelas", "àquelas"),
    ("aquilo", "àquilo"),
)


def validate_wordpiece_encoder(encoder_name: str, tokenizer: Any | None = None) -> None:
    """Fail-fast guard ensuring the encoder/tokenizer uses BERT/DistilBERT/Electra WordPiece `vocab.txt`.

    GrammarCraft's pure-Rust `WordPieceTokenizer` (`crates/engine/src/gector_onnx.rs`) consumes
    WordPiece `vocab.txt` (`##` continuation prefixes, `[CLS]`/`[SEP]`/`[UNK]`) and cannot
    tokenize SentencePiece (`▁`) or byte-level BPE (`Ġ`) models such as mDeBERTa-v3 or XLM-RoBERTa.
    """
    supported_list = ", ".join(sorted(WORDPIECE_ENCODERS))
    cleaned_name = (encoder_name or "").strip()
    lower_name = cleaned_name.lower()

    if not cleaned_name and tokenizer is None:
        raise ValueError(
            "Encoder name is empty; Rust runtime currently supports BERT/DistilBERT/Electra "
            f"WordPiece vocab.txt encoders only ({supported_list})."
        )

    if lower_name:
        for bad in _NON_WORDPIECE_PATTERNS:
            if bad in lower_name:
                raise ValueError(
                    f"Unsupported non-WordPiece encoder `{cleaned_name}` (matched SentencePiece/BPE "
                    f"family `{bad}`). GrammarCraft's pure-Rust WordPieceTokenizer "
                    "(`crates/engine/src/gector_onnx.rs`) currently supports BERT/DistilBERT/Electra "
                    f"WordPiece `vocab.txt` encoders only. Use one of: {supported_list}"
                )
        if (
            cleaned_name not in WORDPIECE_ENCODERS
            and not any(hint in lower_name for hint in _WORDPIECE_FAMILY_HINTS)
            and tokenizer is None
        ):
            raise ValueError(
                f"Encoder `{cleaned_name}` is not a recognized BERT/DistilBERT/Electra WordPiece encoder. "
                "GrammarCraft's pure-Rust WordPieceTokenizer currently supports WordPiece `vocab.txt` "
                f"encoders only. Use one of: {supported_list}"
            )

    if tokenizer is not None:
        tok_cls = type(tokenizer).__name__.lower()
        tok_path = str(getattr(tokenizer, "name_or_path", "") or "").lower()
        for source_label, probe in (("tokenizer class", tok_cls), ("tokenizer name_or_path", tok_path)):
            if not probe:
                continue
            for bad in _NON_WORDPIECE_PATTERNS:
                if bad in probe:
                    raise ValueError(
                        f"Unsupported non-WordPiece {source_label} `{probe}` for encoder `{cleaned_name or tok_path}`. "
                        "GrammarCraft's pure-Rust WordPieceTokenizer currently supports BERT/DistilBERT/Electra "
                        f"WordPiece `vocab.txt` encoders only. Use one of: {supported_list}"
                    )

        backend = getattr(tokenizer, "backend_tokenizer", None)
        backend_model = getattr(backend, "model", None) if backend is not None else None
        if backend_model is not None:
            model_cls = type(backend_model).__name__
            if model_cls and model_cls != "WordPiece":
                raise ValueError(
                    f"Tokenizer backend model `{model_cls}` for `{cleaned_name}` is not WordPiece. "
                    "GrammarCraft's pure-Rust WordPieceTokenizer currently supports BERT/DistilBERT/Electra "
                    f"WordPiece `vocab.txt` encoders only. Use one of: {supported_list}"
                )

        get_vocab = getattr(tokenizer, "get_vocab", None)
        if callable(get_vocab):
            vocab_dict = get_vocab()
            if not vocab_dict:
                raise ValueError(
                    f"Tokenizer for `{cleaned_name}` returned an empty vocabulary; expected a WordPiece `vocab.txt`."
                )
            has_sp_or_bpe = any(tok.startswith("\u2581") or tok.startswith("\u0120") for tok in vocab_dict)
            if has_sp_or_bpe:
                raise ValueError(
                    f"Tokenizer vocabulary for `{cleaned_name}` contains SentencePiece (`▁`) or BPE (`Ġ`) "
                    "markers. GrammarCraft's pure-Rust WordPieceTokenizer currently supports "
                    f"BERT/DistilBERT/Electra WordPiece `vocab.txt` encoders only. Use one of: {supported_list}"
                )
            missing_specials = [sp for sp in ("[CLS]", "[SEP]", "[UNK]") if sp not in vocab_dict]
            if missing_specials:
                raise ValueError(
                    f"Tokenizer vocabulary for `{cleaned_name}` is missing WordPiece special tokens "
                    f"{missing_specials}. GrammarCraft's pure-Rust WordPieceTokenizer currently supports "
                    f"BERT/DistilBERT/Electra WordPiece `vocab.txt` encoders only. Use one of: {supported_list}"
                )
            if len(vocab_dict) >= 64 and not any(tok.startswith("##") for tok in vocab_dict):
                raise ValueError(
                    f"Tokenizer vocabulary for `{cleaned_name}` has no `##` WordPiece continuation tokens. "
                    "GrammarCraft's pure-Rust WordPieceTokenizer currently supports BERT/DistilBERT/Electra "
                    f"WordPiece `vocab.txt` encoders only. Use one of: {supported_list}"
                )


def _match_token_case(source: str, lower_target: str) -> str:
    if (
        len(source) > 1
        and any(ch.isalpha() for ch in source)
        and all((not ch.isalpha()) or ch.isupper() for ch in source)
    ):
        return lower_target.upper()
    if source[:1].isupper():
        return lower_target[:1].upper() + lower_target[1:]
    return lower_target


def apply_edit_tags_to_tokens(tokens: list[str], tags: list[str]) -> list[str]:
    """Applies one GECToR tag pass (`$START` + per-token tags) matching `crates/rules/src/edit_tags.rs`."""
    out: list[str] = []
    if tags and tags[0].startswith("$APPEND_") and len(tags[0]) > len("$APPEND_"):
        out.append(tags[0][len("$APPEND_") :])

    for idx, src_tok in enumerate(tokens):
        tag = tags[idx + 1] if idx + 1 < len(tags) else "$KEEP"
        if tag == "$KEEP":
            out.append(src_tok)
        elif tag == "$DELETE":
            continue
        elif tag.startswith("$REPLACE_") and len(tag) > len("$REPLACE_"):
            out.append(tag[len("$REPLACE_") :])
        elif tag.startswith("$APPEND_") and len(tag) > len("$APPEND_"):
            out.append(src_tok)
            out.append(tag[len("$APPEND_") :])
        elif tag == "$TRANSFORM_CASE_LOWER":
            out.append(src_tok.lower())
        elif tag == "$TRANSFORM_CASE_UPPER":
            out.append(src_tok.upper())
        elif tag == "$TRANSFORM_CASE_CAPITAL":
            if src_tok and src_tok[0].isalpha():
                out.append(src_tok[0].upper() + src_tok[1:].lower())
            else:
                out.append(src_tok)
        elif tag == "$TRANSFORM_SUFFIX_ADD_S":
            out.append(src_tok + "s" if src_tok.isalpha() else src_tok)
        elif tag == "$TRANSFORM_SUFFIX_DROP_S":
            out.append(src_tok[:-1] if len(src_tok) > 1 and src_tok.isalpha() and src_tok.endswith("s") else src_tok)
        elif tag == "$TRANSFORM_SUFFIX_ADD_ES":
            out.append(src_tok + "es" if src_tok.isalpha() else src_tok)
        elif tag == "$TRANSFORM_SUFFIX_DROP_ES":
            out.append(src_tok[:-2] if len(src_tok) > 2 and src_tok.isalpha() and src_tok.endswith("es") else src_tok)
        elif tag == "$TRANSFORM_SUFFIX_ADD_ED":
            out.append(src_tok + "ed" if src_tok.isalpha() else src_tok)
        elif tag == "$TRANSFORM_SUFFIX_DROP_ED":
            out.append(src_tok[:-2] if len(src_tok) > 2 and src_tok.isalpha() and src_tok.endswith("ed") else src_tok)
        elif tag == "$TRANSFORM_SUFFIX_ADD_ING":
            out.append(src_tok + "ing" if src_tok.isalpha() else src_tok)
        elif tag == "$TRANSFORM_SUFFIX_DROP_ING":
            out.append(src_tok[:-3] if len(src_tok) > 3 and src_tok.isalpha() and src_tok.endswith("ing") else src_tok)
        elif tag == "$TRANSFORM_PT_ADD_M":
            out.append(src_tok + "m" if src_tok.isalpha() else src_tok)
        elif tag == "$TRANSFORM_PT_DROP_M":
            out.append(src_tok[:-1] if len(src_tok) > 1 and src_tok.isalpha() and src_tok.endswith("m") else src_tok)
        elif tag == "$TRANSFORM_PT_ADD_CRASIS":
            low = src_tok.lower()
            mapped = next((_match_token_case(src_tok, cr) for pl, cr in _PT_CRASIS_PAIRS if low == pl), None)
            out.append(mapped if mapped is not None else src_tok)
        elif tag == "$TRANSFORM_PT_DROP_CRASIS":
            low = src_tok.lower()
            mapped = next((_match_token_case(src_tok, pl) for pl, cr in _PT_CRASIS_PAIRS if low == cr), None)
            out.append(mapped if mapped is not None else src_tok)
        elif tag == "$TRANSFORM_PT_PLURAL_AO":
            low = src_tok.lower()
            if src_tok.isalpha() and low.endswith("ão") and len(low) > 2:
                out.append(_match_token_case(src_tok, low[:-2] + "ões"))
            else:
                out.append(src_tok)
        elif tag == "$TRANSFORM_PT_SINGULAR_AO":
            low = src_tok.lower()
            if src_tok.isalpha() and low.endswith("ões") and len(low) > 3:
                out.append(_match_token_case(src_tok, low[:-3] + "ão"))
            else:
                out.append(src_tok)
        elif tag == "$TRANSFORM_PT_PLURAL_L":
            low = src_tok.lower()
            mapped = None
            if src_tok.isalpha():
                for frm, to in (("al", "ais"), ("el", "eis"), ("ol", "ois"), ("ul", "uis")):
                    if low.endswith(frm) and len(low) > 2:
                        mapped = _match_token_case(src_tok, low[:-2] + to)
                        break
            out.append(mapped if mapped is not None else src_tok)
        elif tag == "$TRANSFORM_PT_VERB_3PL":
            low = src_tok.lower()
            mapped = None
            if src_tok.isalpha():
                for frm, to in (("ou", "aram"), ("eu", "eram"), ("iu", "iram")):
                    if low.endswith(frm) and len(low) >= 4:
                        mapped = _match_token_case(src_tok, low[:-2] + to)
                        break
            out.append(mapped if mapped is not None else src_tok)
        else:
            out.append(src_tok)
    return out


def extract_token_edits(src_tokens: list[str], hyp_tokens: list[str]) -> set[tuple[int, int, str]]:
    """Extracts minimal ERRANT-style token edit spans `(start_tok, end_tok, replacement)` via SequenceMatcher."""
    edits: set[tuple[int, int, str]] = set()
    if src_tokens == hyp_tokens:
        return edits
    matcher = difflib.SequenceMatcher(a=src_tokens, b=hyp_tokens, autojunk=False)
    for opcode, i1, i2, j1, j2 in matcher.get_opcodes():
        if opcode == "equal":
            continue
        if opcode == "delete":
            edits.add((i1, i2, ""))
        else:
            edits.add((i1, i2, " ".join(hyp_tokens[j1:j2])))
    return edits


def score_edit_spans(
    src_tokens: list[str],
    hyp_tokens: list[str],
    tgt_tokens: list[str],
) -> tuple[int, int, int]:
    """Computes ERRANT-style edit-span `(tp, fp, fn)` matching `crates/rules/src/edit_tags.rs::score_edit_pair`."""
    hyp_edits = extract_token_edits(src_tokens, hyp_tokens)
    ref_edits = extract_token_edits(src_tokens, tgt_tokens)
    tp = len(hyp_edits & ref_edits)
    fp = len(hyp_edits - ref_edits)
    fn = len(ref_edits - hyp_edits)
    return tp, fp, fn


def compute_f05(tp: int, fp: int, fn: int) -> tuple[float, float, float]:
    """Computes `(precision, recall, f05)` matching `crates/rules/src/edit_tags.rs::EditF05Metrics::from_counts`."""
    prec = tp / (tp + fp) if (tp + fp) else 1.0
    rec = tp / (tp + fn) if (tp + fn) else 1.0
    denom = 0.25 * prec + rec
    f05 = (1.25 * prec * rec) / denom if denom else 0.0
    return prec, rec, f05


@dataclass(frozen=True)
class SampleRow:
    sample_id: str
    lang: str
    split: str
    src: str
    tgt: str
    tokens: list[str]
    tags: list[str]
    error_kinds: list[str]


def load_jsonl_dataset(path: Path) -> list[SampleRow]:
    rows: list[SampleRow] = []
    with path.open("r", encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if not line:
                continue
            obj = json.loads(line)
            rows.append(
                SampleRow(
                    sample_id=str(obj["id"]),
                    lang=str(obj["lang"]),
                    split=str(obj["split"]),
                    src=str(obj["src"]),
                    tgt=str(obj["tgt"]),
                    tokens=list(obj["tokens"]),
                    tags=list(obj["tags"]),
                    error_kinds=list(obj.get("error_kinds", [])),
                )
            )
    return rows


def build_vocab(train_rows: list[SampleRow], max_vocab: int = 5000, min_freq: int = 2) -> list[str]:
    counts: Counter[str] = Counter()
    for row in train_rows:
        for tag in row.tags:
            if tag not in ("$KEEP", "$DELETE"):
                counts[tag] += 1
    filtered = [tag for tag, freq in counts.most_common() if freq >= min_freq]
    if not filtered:
        filtered = [tag for tag, _ in counts.most_common()]
    extras = filtered[: max(0, max_vocab - 2)]
    return ["$KEEP", "$DELETE", *extras]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def build_manifest_entry(
    model_id: str,
    label: str,
    onnx_path: Path,
    spdx_license: str,
    release_url: str,
) -> dict[str, Any]:
    return {
        "schema_version": 1,
        "models": [
            {
                "id": model_id,
                "label": label,
                "task": "text.complete",
                "version": "0.1.0",
                "spdx_license": spdx_license,
                "source_url": release_url,
                "sha256": sha256_file(onnx_path),
                "size_bytes": onnx_path.stat().st_size,
                "filename": onnx_path.name,
                "rten_compat": "0.28",
            }
        ],
    }


def export_wordpiece_vocab(
    tokenizer: Any,
    dest: Path,
    encoder_name: str | None = None,
) -> dict[str, Any]:
    """Exports standard `vocab.txt` (one token per line, index == token ID) for pure-Rust WordPiece."""
    resolved_name = encoder_name if encoder_name is not None else str(getattr(tokenizer, "name_or_path", "") or "")
    validate_wordpiece_encoder(resolved_name, tokenizer=tokenizer)
    vocab_dict: dict[str, int] = tokenizer.get_vocab()
    max_id = max(vocab_dict.values()) if vocab_dict else 0
    ordered = ["[UNK]"] * (max_id + 1)
    for tok, idx in vocab_dict.items():
        if 0 <= idx <= max_id:
            ordered[idx] = tok
    dest.write_text("\n".join(ordered) + "\n", encoding="utf-8")
    return {
        "cls_id": int(getattr(tokenizer, "cls_token_id", 101) or 101),
        "sep_id": int(getattr(tokenizer, "sep_token_id", 102) or 102),
        "unk_id": int(getattr(tokenizer, "unk_token_id", 100) or 100),
        "pad_id": int(getattr(tokenizer, "pad_token_id", 0) or 0),
        "do_lower_case": bool(getattr(tokenizer, "do_lower_case", False)),
    }


def truncate_encoder_layers(encoder: Any, target_layers: int) -> int:
    """Keeps `target_layers` evenly-spaced transformer blocks (e.g. 12 -> 6 for BERTimbau INT8)."""
    if target_layers <= 0:
        return 0
    if hasattr(encoder, "encoder") and hasattr(encoder.encoder, "layer"):
        layers = encoder.encoder.layer
        total = len(layers)
        if target_layers < total:
            indices = [round(i * (total - 1) / max(target_layers - 1, 1)) for i in range(target_layers)]
            encoder.encoder.layer = type(layers)([layers[i] for i in indices])
            encoder.config.num_hidden_layers = target_layers
            return target_layers
        return total
    if hasattr(encoder, "transformer") and hasattr(encoder.transformer, "layer"):
        layers = encoder.transformer.layer
        total = len(layers)
        if target_layers < total:
            indices = [round(i * (total - 1) / max(target_layers - 1, 1)) for i in range(target_layers)]
            encoder.transformer.layer = type(layers)([layers[i] for i in indices])
            encoder.config.n_layers = target_layers
            return target_layers
        return total
    return 0


def train_and_export_onnx(args: argparse.Namespace) -> None:
    # Fail fast BEFORE importing heavy ML deps or downloading weights if encoder is non-WordPiece.
    validate_wordpiece_encoder(args.encoder)
    if args.teacher_encoder:
        validate_wordpiece_encoder(args.teacher_encoder)

    if args.encoder not in PERMISSIVE_ENCODERS:
        allowed = ", ".join(sorted(WORDPIECE_ENCODERS))
        raise SystemExit(f"Encoder `{args.encoder}` is not on the permissive WordPiece allowlist ({allowed})")
    if args.teacher_encoder and args.teacher_encoder not in PERMISSIVE_ENCODERS:
        allowed = ", ".join(sorted(WORDPIECE_ENCODERS))
        raise SystemExit(
            f"Teacher encoder `{args.teacher_encoder}` is not on the permissive WordPiece allowlist ({allowed})"
        )

    try:
        import time
        import torch
        import torch.nn as nn
        import torch.nn.functional as F
        from torch.utils.data import DataLoader, Dataset
        from transformers import AutoModel, AutoTokenizer
    except ImportError as exc:
        raise SystemExit(
            "PyTorch + transformers are required for neural Transformer training.\n"
            "Install into a venv/Colab: pip install torch transformers onnx onnxruntime datasets\n"
            f"Missing dependency: {exc}"
        ) from exc

    rows = load_jsonl_dataset(Path(args.dataset))
    train_rows = [r for r in rows if r.split == "train"]
    dev_rows = [r for r in rows if r.split == "dev"]
    frozen_rows = [r for r in rows if r.split == "frozen_test"]
    if not train_rows:
        raise SystemExit("Dataset contains zero `train` rows.")

    vocab = build_vocab(train_rows, max_vocab=args.max_vocab, min_freq=args.min_tag_freq)
    tag_to_id = {tag: idx for idx, tag in enumerate(vocab)}
    lang = args.lang or train_rows[0].lang
    print(
        f"Loaded dataset: train={len(train_rows)}, dev={len(dev_rows)}, "
        f"frozen_test={len(frozen_rows)}, vocab={len(vocab)}, lang={lang}",
        flush=True,
    )

    class TwoHeadGector(nn.Module):
        def __init__(
            self,
            encoder_name: str,
            num_tags: int,
            truncate_layers: int,
            grad_checkpointing: bool = False,
        ) -> None:
            super().__init__()
            # Use eager attention for clean standard MatMul/Softmax ONNX export (rten-friendly).
            try:
                self.encoder = AutoModel.from_pretrained(encoder_name, attn_implementation="eager")
            except TypeError:
                self.encoder = AutoModel.from_pretrained(encoder_name)
            kept = truncate_encoder_layers(self.encoder, truncate_layers)
            if kept:
                print(f"[{encoder_name}] Active transformer layers: {kept}", flush=True)
            else:
                total_l = getattr(self.encoder.config, "num_hidden_layers", getattr(self.encoder.config, "n_layers", 0))
                print(f"[{encoder_name}] Active transformer layers: {total_l} (full encoder)", flush=True)
            if grad_checkpointing and hasattr(self.encoder, "gradient_checkpointing_enable"):
                self.encoder.gradient_checkpointing_enable()
                print(f"[{encoder_name}] Gradient checkpointing enabled", flush=True)
            hidden = self.encoder.config.hidden_size
            self.dropout = nn.Dropout(0.1)
            self.edit_head = nn.Linear(hidden, num_tags)
            self.detect_head = nn.Linear(hidden, 1)

        def forward_logits(
            self, input_ids: torch.Tensor, attention_mask: torch.Tensor
        ) -> tuple[torch.Tensor, torch.Tensor]:
            # Cast to long inside graph so ONNX accepts int32 inputs cleanly on `rten` 0.28.
            out = self.encoder(
                input_ids=input_ids.to(torch.long),
                attention_mask=attention_mask.to(torch.long),
            )
            hidden = out.last_hidden_state
            dropped = self.dropout(hidden)
            edit_logits = self.edit_head(dropped)
            detect_logits = self.detect_head(dropped)
            return edit_logits, detect_logits

        def forward(
            self, input_ids: torch.Tensor, attention_mask: torch.Tensor
        ) -> tuple[torch.Tensor, torch.Tensor]:
            edit_logits, detect_logits = self.forward_logits(input_ids, attention_mask)
            return edit_logits, torch.sigmoid(detect_logits)

    tokenizer = AutoTokenizer.from_pretrained(args.encoder)
    validate_wordpiece_encoder(args.encoder, tokenizer=tokenizer)
    pad_id = int(getattr(tokenizer, "pad_token_id", 0) or 0)

    pretok_cache: dict[int, dict[str, Any]] | None = None
    if args.pretokenize_ram:
        t_tok = time.perf_counter()
        pretok_cache = {}
        chunk_size = 4096
        for start in range(0, len(train_rows), chunk_size):
            chunk = train_rows[start : start + chunk_size]
            words_batch = [["$START", *r.tokens] for r in chunk]
            enc = tokenizer(
                words_batch,
                is_split_into_words=True,
                truncation=True,
                max_length=args.max_length,
            )
            ids_batch = enc["input_ids"]
            mask_batch = enc["attention_mask"]
            for b_idx, row in enumerate(chunk):
                word_ids = enc.word_ids(batch_index=b_idx)
                edit_targets: list[int] = []
                det_targets: list[float] = []
                det_mask: list[float] = []
                seen: set[int] = set()
                for w_id in word_ids:
                    if w_id is None or w_id in seen or w_id >= len(row.tags):
                        edit_targets.append(-100)
                        det_targets.append(0.0)
                        det_mask.append(0.0)
                    else:
                        seen.add(w_id)
                        t_id = tag_to_id.get(row.tags[w_id], 0)
                        edit_targets.append(t_id)
                        det_targets.append(0.0 if t_id == 0 else 1.0)
                        det_mask.append(1.0)
                pretok_cache[id(row)] = {
                    "input_ids": ids_batch[b_idx],
                    "attention_mask": mask_batch[b_idx],
                    "edit_targets": edit_targets,
                    "det_targets": det_targets,
                    "det_mask": det_mask,
                }
        print(
            f"[pretokenize-ram] Cached {len(pretok_cache)} tokenized training rows in system RAM "
            f"in {time.perf_counter() - t_tok:.1f}s",
            flush=True,
        )

    class GectorDataset(Dataset):
        def __init__(self, items: list[SampleRow]) -> None:
            self.items = items

        def __len__(self) -> int:
            return len(self.items)

        def __getitem__(self, idx: int) -> dict[str, Any]:
            row = self.items[idx]
            if pretok_cache is not None:
                cached_item = pretok_cache.get(id(row))
                if cached_item is not None:
                    return cached_item
            words = ["$START", *row.tokens]
            enc = tokenizer(
                words,
                is_split_into_words=True,
                truncation=True,
                max_length=args.max_length,
            )
            word_ids = enc.word_ids()
            edit_targets: list[int] = []
            det_targets: list[float] = []
            det_mask: list[float] = []
            seen: set[int] = set()
            for w_id in word_ids:
                if w_id is None or w_id in seen or w_id >= len(row.tags):
                    edit_targets.append(-100)
                    det_targets.append(0.0)
                    det_mask.append(0.0)
                else:
                    seen.add(w_id)
                    t_id = tag_to_id.get(row.tags[w_id], 0)
                    edit_targets.append(t_id)
                    det_targets.append(0.0 if t_id == 0 else 1.0)
                    det_mask.append(1.0)
            return {
                "input_ids": enc["input_ids"],
                "attention_mask": enc["attention_mask"],
                "edit_targets": edit_targets,
                "det_targets": det_targets,
                "det_mask": det_mask,
            }

    def collate_batch(batch: list[dict[str, Any]]) -> dict[str, torch.Tensor]:
        max_len = max(len(x["input_ids"]) for x in batch)
        b_ids, b_mask, b_edit, b_det, b_dmask = [], [], [], [], []
        for x in batch:
            pad = max_len - len(x["input_ids"])
            b_ids.append(x["input_ids"] + [pad_id] * pad)
            b_mask.append(x["attention_mask"] + [0] * pad)
            b_edit.append(x["edit_targets"] + [-100] * pad)
            b_det.append(x["det_targets"] + [0.0] * pad)
            b_dmask.append(x["det_mask"] + [0.0] * pad)
        return {
            "input_ids": torch.tensor(b_ids, dtype=torch.int32),
            "attention_mask": torch.tensor(b_mask, dtype=torch.int32),
            "edit_targets": torch.tensor(b_edit, dtype=torch.long),
            "det_targets": torch.tensor(b_det, dtype=torch.float32),
            "det_mask": torch.tensor(b_dmask, dtype=torch.float32),
        }

    if args.num_workers > 0:
        os.environ.setdefault("TOKENIZERS_PARALLELISM", "false")

    device = torch.device("cuda" if torch.cuda.is_available() and not args.cpu else "cpu")
    gpu_name = "cpu"
    if device.type == "cuda":
        torch.backends.cuda.matmul.allow_tf32 = True
        torch.backends.cudnn.allow_tf32 = True
        props = torch.cuda.get_device_properties(0)
        gpu_name = f"{props.name} ({props.total_memory / (1024 ** 3):.1f} GB)"
        bf16_ok = bool(getattr(torch.cuda, "is_bf16_supported", lambda: False)())
        if args.precision == "bf16" or (args.precision == "auto" and bf16_ok):
            amp_dtype = torch.bfloat16
            use_amp = True
            use_scaler = False
            prec_label = "bf16+tf32"
        elif args.precision == "fp32":
            amp_dtype = torch.float32
            use_amp = False
            use_scaler = False
            prec_label = "fp32+tf32"
        else:
            amp_dtype = torch.float16
            use_amp = True
            use_scaler = True
            prec_label = "fp16"
    else:
        amp_dtype = torch.float32
        use_amp = False
        use_scaler = False
        prec_label = "fp32"

    grad_accum = max(1, int(args.grad_accum_steps))
    print(
        f"Training on device={device} ({gpu_name}, precision={prec_label}, "
        f"batch_size={args.batch_size}, grad_accum={grad_accum}, eff_batch={args.batch_size * grad_accum}, "
        f"max_length={args.max_length}, workers={args.num_workers})",
        flush=True,
    )

    # Slightly downweight $KEEP to counter ~90% class imbalance while preserving precision.
    class_weights = torch.ones(len(vocab), dtype=torch.float32, device=device)
    class_weights[0] = max(0.1, min(1.0, float(args.keep_class_weight)))
    edit_loss_fn = nn.CrossEntropyLoss(
        weight=class_weights,
        ignore_index=-100,
        label_smoothing=max(0.0, min(0.1, float(args.label_smoothing))),
    )
    detect_loss_fn = nn.BCEWithLogitsLoss(reduction="none")
    scaler = torch.amp.GradScaler("cuda", enabled=use_scaler)

    def run_stage(
        target_model: nn.Module,
        stage_rows: list[SampleRow],
        epochs: int,
        lr: float,
        label: str,
        stage_batch_size: int,
        stage_grad_accum: int,
        teacher_model: nn.Module | None = None,
    ) -> None:
        if not stage_rows or epochs <= 0:
            return
        dl_kwargs: dict[str, Any] = {
            "batch_size": stage_batch_size,
            "shuffle": True,
            "collate_fn": collate_batch,
            "num_workers": args.num_workers,
            "pin_memory": (device.type == "cuda"),
            "persistent_workers": (args.num_workers > 0),
        }
        if args.num_workers > 0:
            dl_kwargs["prefetch_factor"] = 4
        loader = DataLoader(GectorDataset(stage_rows), **dl_kwargs)
        optimizer = torch.optim.AdamW(target_model.parameters(), lr=lr, weight_decay=0.01)
        total_batches = len(loader)
        opt_steps_per_epoch = max(1, math.ceil(total_batches / stage_grad_accum))
        total_steps = max(1, opt_steps_per_epoch * epochs)
        warmup_steps = int(total_steps * max(0.0, min(0.5, args.warmup_ratio)))

        def lr_lambda(step: int) -> float:
            if warmup_steps > 0 and step < warmup_steps:
                return float(step + 1) / float(warmup_steps)
            progress = float(step - warmup_steps) / float(max(1, total_steps - warmup_steps))
            return max(0.05, 0.5 * (1.0 + math.cos(math.pi * min(1.0, progress))))

        scheduler = torch.optim.lr_scheduler.LambdaLR(optimizer, lr_lambda)
        target_model.train()
        distill_t = max(0.5, float(args.distill_temp))
        distill_alpha = max(0.0, min(0.9, float(args.distill_alpha)))
        distill_k = min(max(8, int(args.distill_top_k)), len(vocab))

        for epoch in range(epochs):
            total_loss = 0.0
            steps = 0
            optimizer.zero_grad(set_to_none=True)
            for batch_idx, batch in enumerate(loader, start=1):
                input_ids = batch["input_ids"].to(device, non_blocking=True)
                attn_mask = batch["attention_mask"].to(device, non_blocking=True)
                y_edit = batch["edit_targets"].to(device, non_blocking=True)
                y_det = batch["det_targets"].to(device, non_blocking=True)
                m_det = batch["det_mask"].to(device, non_blocking=True)

                if teacher_model is not None:
                    with torch.no_grad(), torch.amp.autocast("cuda", dtype=amp_dtype, enabled=use_amp):
                        t_edit, t_det = teacher_model.forward_logits(input_ids, attn_mask)

                with torch.amp.autocast("cuda", dtype=amp_dtype, enabled=use_amp):
                    edit_logits, detect_logits = target_model.forward_logits(input_ids, attn_mask)
                    loss_e = edit_loss_fn(edit_logits.view(-1, len(vocab)), y_edit.view(-1))
                    raw_d = detect_loss_fn(detect_logits.squeeze(-1), y_det) * m_det
                    loss_d = raw_d.sum() / m_det.sum().clamp_min(1.0)
                    hard_loss = loss_e + 0.5 * loss_d

                    if teacher_model is not None and distill_alpha > 0.0:
                        valid = y_edit != -100
                        if valid.any():
                            t_valid = t_edit[valid]
                            s_valid = edit_logits[valid]
                            t_top_vals, t_top_idx = torch.topk(t_valid, k=distill_k, dim=-1)
                            s_top_vals = torch.gather(s_valid, dim=-1, index=t_top_idx)
                            p_t = F.softmax(t_top_vals.float() / distill_t, dim=-1)
                            log_p_s = F.log_softmax(s_top_vals.float() / distill_t, dim=-1)
                            loss_kl = F.kl_div(log_p_s, p_t, reduction="batchmean") * (distill_t * distill_t)
                        else:
                            loss_kl = torch.zeros((), device=device, dtype=torch.float32)
                        t_det_p = torch.sigmoid(t_det.squeeze(-1).float())
                        loss_det_kd = (
                            F.binary_cross_entropy_with_logits(
                                detect_logits.squeeze(-1).float(),
                                t_det_p,
                                reduction="none",
                            )
                            * m_det
                        ).sum() / m_det.sum().clamp_min(1.0)
                        loss = (1.0 - distill_alpha) * hard_loss + distill_alpha * (loss_kl + 0.5 * loss_det_kd)
                    else:
                        loss = hard_loss
                    scaled_loss = loss / stage_grad_accum

                if use_scaler:
                    scaler.scale(scaled_loss).backward()
                else:
                    scaled_loss.backward()

                is_step = (batch_idx % stage_grad_accum == 0) or (batch_idx == total_batches)
                if is_step:
                    if use_scaler:
                        scaler.unscale_(optimizer)
                        torch.nn.utils.clip_grad_norm_(target_model.parameters(), 1.0)
                        scaler.step(optimizer)
                        scaler.update()
                    else:
                        torch.nn.utils.clip_grad_norm_(target_model.parameters(), 1.0)
                        optimizer.step()
                    optimizer.zero_grad(set_to_none=True)
                    scheduler.step()

                total_loss += float(loss.item())
                steps += 1
                if steps % 500 == 0:
                    vram_note = (
                        f" peak_vram={torch.cuda.max_memory_allocated() / (1024 ** 3):.1f}GB"
                        if device.type == "cuda"
                        else ""
                    )
                    print(
                        f"[{label}] epoch {epoch + 1}/{epochs} step {steps}/{total_batches} "
                        f"loss={total_loss / steps:.4f} lr={scheduler.get_last_lr()[0]:.2e}{vram_note}",
                        flush=True,
                    )
            avg = total_loss / max(steps, 1)
            print(f"[{label}] epoch {epoch + 1}/{epochs} steps={steps} avg_loss={avg:.4f}", flush=True)

    def export_bundle(
        export_model: nn.Module,
        bundle_model_id: str,
        bundle_encoder: str,
        cal_metrics: dict[str, Any],
        frz_metrics: dict[str, Any],
        bundle_dir: Path,
        extra_meta: dict[str, Any] | None = None,
    ) -> None:
        bundle_dir.mkdir(parents=True, exist_ok=True)
        fp32_onnx = bundle_dir / f"{bundle_model_id}-fp32.onnx"
        final_onnx = fp32_onnx

        export_model.eval().to(device="cpu", dtype=torch.float32)
        dummy_ids = torch.ones((1, 16), dtype=torch.int32)
        dummy_mask = torch.ones((1, 16), dtype=torch.int32)
        export_kwargs: dict[str, Any] = {
            "input_names": ["input_ids", "attention_mask"],
            "output_names": ["edit_logits", "detect_probs"],
            "dynamic_axes": {
                "input_ids": {0: "batch", 1: "seq"},
                "attention_mask": {0: "batch", 1: "seq"},
                "edit_logits": {0: "batch", 1: "seq"},
                "detect_probs": {0: "batch", 1: "seq"},
            },
            "opset_version": 17,
        }
        if "dynamo" in inspect.signature(torch.onnx.export).parameters:
            export_kwargs["dynamo"] = False
        torch.onnx.export(export_model, (dummy_ids, dummy_mask), str(fp32_onnx), **export_kwargs)

        if args.quantize_int8:
            try:
                import onnx
                from onnxruntime.quantization import QuantType, quantize_dynamic

                quant_input = fp32_onnx
                prep_onnx = bundle_dir / f"{bundle_model_id}-prep.onnx"
                try:
                    from onnxruntime.quantization.shape_inference import quant_pre_process

                    quant_pre_process(str(fp32_onnx), str(prep_onnx))
                    quant_input = prep_onnx
                except Exception as prep_exc:
                    print(f"info: skipping quant_pre_process ({prep_exc})")

                # Exclude classification heads (edit_head, detect_head) to avoid INT8 logit squashing.
                proto = onnx.load(str(quant_input), load_external_data=False)
                all_node_names = [n.name for n in proto.graph.node if n.name]
                head_nodes = [n for n in all_node_names if "edit_head" in n or "detect_head" in n]
                deep_tail_nodes = sorted(
                    set(
                        head_nodes
                        + [
                            n
                            for n in all_node_names
                            if any(
                                tag in n
                                for tag in (
                                    "layer.9/",
                                    "layer.10/",
                                    "layer.11/",
                                    "layer.21/",
                                    "layer.22/",
                                    "layer.23/",
                                )
                            )
                        ]
                    )
                )

                int8_onnx = bundle_dir / f"{bundle_model_id}-int8.onnx"
                # `reduce_range=True` constrains INT8 weights to [-64, 63], preventing
                # 16-bit `vpmaddubsw` saturation on AVX2 x86_64 CPUs without VNNI
                # (affecting both ONNX Runtime and `rten`).
                quant_mode = "int8_per_channel_reduce_range_fp32_heads"
                quantize_dynamic(
                    model_input=str(quant_input),
                    model_output=str(int8_onnx),
                    weight_type=QuantType.QInt8,
                    per_channel=True,
                    reduce_range=True,
                    nodes_to_exclude=head_nodes,
                )

                # Verify actual exported ONNX edit-span F0.5 on Dev subset to catch 12L/24L outlier collapse!
                fp32_dev_f05 = float(cal_metrics.get("f05", 0.0))
                onnx_check = evaluate_onnx_split(
                    int8_onnx,
                    tokenizer,
                    dev_rows,
                    tag_to_id,
                    args.max_length,
                    limit=min(400, max(100, args.dev_eval_limit)),
                    keep_bias=cal_metrics["keep_bias"],
                    min_error_prob=cal_metrics["min_error_prob"],
                    min_edit_confidence=cal_metrics.get("min_edit_confidence", 0.45),
                    max_iterations=args.max_iterations,
                )
                if onnx_check is not None:
                    print(
                        f"ONNX INT8 Dev check ({quant_mode}): {json.dumps(onnx_check)} "
                        f"(fp32_dev_f05={fp32_dev_f05:.4f})",
                        flush=True,
                    )
                    if fp32_dev_f05 > 0.2 and onnx_check["f05"] < fp32_dev_f05 * 0.95:
                        print(
                            "warning: per-channel INT8 dropped >5% F0.5 (deep transformer outlier channels); "
                            "retrying mixed INT8 with FP32 tail layers + heads...",
                            flush=True,
                        )
                        quant_mode = "int8_mixed_reduce_range_fp32_tail_and_heads"
                        quantize_dynamic(
                            model_input=str(quant_input),
                            model_output=str(int8_onnx),
                            weight_type=QuantType.QInt8,
                            per_channel=True,
                            reduce_range=True,
                            nodes_to_exclude=deep_tail_nodes,
                        )
                        onnx_check = evaluate_onnx_split(
                            int8_onnx,
                            tokenizer,
                            dev_rows,
                            tag_to_id,
                            args.max_length,
                            limit=min(400, max(100, args.dev_eval_limit)),
                            keep_bias=cal_metrics["keep_bias"],
                            min_error_prob=cal_metrics["min_error_prob"],
                            min_edit_confidence=cal_metrics.get("min_edit_confidence", 0.45),
                            max_iterations=args.max_iterations,
                        )
                        print(
                            f"ONNX Mixed INT8 Dev check ({quant_mode}): {json.dumps(onnx_check)}",
                            flush=True,
                        )

                prep_onnx.unlink(missing_ok=True)
                if onnx_check is not None and fp32_dev_f05 > 0.2 and onnx_check["f05"] < fp32_dev_f05 * 0.90:
                    print(
                        "warning: INT8 still degraded >10% F0.5; keeping lossless FP32 ONNX artifact.",
                        flush=True,
                    )
                    int8_onnx.unlink(missing_ok=True)
                    final_onnx = fp32_onnx
                    quant_mode = "fp32_fallback"
                else:
                    final_onnx = int8_onnx
                    if not args.keep_fp32:
                        fp32_onnx.unlink(missing_ok=True)
                if extra_meta is None:
                    extra_meta = {}
                extra_meta["quantization_mode"] = quant_mode
                if onnx_check is not None:
                    extra_meta["onnx_dev_verification"] = onnx_check
            except ImportError:
                print("warning: onnxruntime quantization unavailable; keeping FP32 ONNX artifact.")

        tok_meta = export_wordpiece_vocab(tokenizer, bundle_dir / "vocab.txt", encoder_name=bundle_encoder)
        onnx_sha = sha256_file(final_onnx)
        gector_meta: dict[str, Any] = {
            "schema_version": 1,
            "model_id": bundle_model_id,
            "lang": lang,
            "encoder": bundle_encoder,
            "spdx_license": PERMISSIVE_ENCODERS[bundle_encoder],
            "onnx_filename": final_onnx.name,
            "onnx_sha256": onnx_sha,
            "vocab_filename": "vocab.txt",
            "max_length": args.max_length,
            "keep_index": 0,
            "vocab": vocab,
            "tokenizer": tok_meta,
            "calibration": {
                "keep_bias": cal_metrics["keep_bias"],
                "min_error_prob": cal_metrics["min_error_prob"],
                "min_edit_confidence": cal_metrics.get("min_edit_confidence", 0.45),
                "max_iterations": args.max_iterations,
                "verify_edits": args.verify_edits,
            },
            "dev_metrics": cal_metrics,
            "frozen_metrics": frz_metrics,
        }
        if extra_meta:
            gector_meta.update(extra_meta)
        (bundle_dir / "gector_meta.json").write_text(
            json.dumps(gector_meta, indent=2, ensure_ascii=False),
            encoding="utf-8",
        )
        manifest = build_manifest_entry(
            model_id=bundle_model_id,
            label=f"GrammarCraft GECToR {lang} ({bundle_encoder})",
            onnx_path=final_onnx,
            spdx_license=PERMISSIVE_ENCODERS[bundle_encoder],
            release_url=f"https://models.storytold.org/grammarcraft/{final_onnx.name}",
        )
        (bundle_dir / "onnx-manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
        size_mb = final_onnx.stat().st_size / (1024 * 1024)
        print(f"Exported ONNX bundle in {bundle_dir}: {final_onnx.name} ({size_mb:.1f} MB, sha256={onnx_sha})", flush=True)
        if args.benchmark_onnx:
            benchmark_onnx_cpu_latency(final_onnx, iterations=args.benchmark_iterations, budget_ms=args.budget_ms)

    # Stage splits: Stage 1 synthetic errors; Stage 2 multi-error focus; Stage 3 full precision mix
    stage1_rows = [r for r in train_rows if r.error_kinds]
    stage2_rows = [r for r in stage1_rows if len(r.error_kinds) >= 2] or stage1_rows
    eval_bs = max(32, min(args.batch_size, 128))

    teacher_model: TwoHeadGector | None = None
    teacher_meta: dict[str, Any] = {}
    if args.teacher_encoder:
        t_bs = args.teacher_batch_size or max(32, args.batch_size // 2)
        t_ga = args.teacher_grad_accum or max(1, (args.batch_size * grad_accum) // t_bs)
        t_lr = args.teacher_lr or (args.lr * 0.65)
        print(
            f"=== Phase A: Training Teacher `{args.teacher_encoder}` "
            f"(batch={t_bs}x{t_ga}={t_bs * t_ga}, lr={t_lr:.2e}) ===",
            flush=True,
        )
        teacher_model = TwoHeadGector(
            args.teacher_encoder,
            len(vocab),
            truncate_layers=0,
            grad_checkpointing=args.grad_checkpointing,
        ).to(device)
        run_stage(teacher_model, stage1_rows, args.teacher_stage1_epochs, t_lr, "teacher-s1", t_bs, t_ga)
        run_stage(teacher_model, stage2_rows, args.teacher_stage2_epochs, t_lr * 0.5, "teacher-s2", t_bs, t_ga)
        run_stage(teacher_model, train_rows, args.teacher_stage3_epochs, t_lr * 0.25, "teacher-s3", t_bs, t_ga)

        t_cal = calibrate_on_dev(
            teacher_model,
            tokenizer,
            dev_rows,
            tag_to_id,
            device,
            args.max_length,
            args.dev_eval_limit,
            eval_batch_size=min(eval_bs, 64),
            use_amp=use_amp,
            amp_dtype=amp_dtype,
        )
        print(f"Teacher Dev calibration: {json.dumps(t_cal)}", flush=True)
        t_frozen = evaluate_split_with_calibration(
            teacher_model,
            tokenizer,
            frozen_rows,
            tag_to_id,
            device,
            args.max_length,
            args.dev_eval_limit,
            t_cal["keep_bias"],
            t_cal["min_error_prob"],
            min_edit_confidence=t_cal.get("min_edit_confidence", 0.45),
            eval_batch_size=min(eval_bs, 64),
            use_amp=use_amp,
            amp_dtype=amp_dtype,
        )
        print(f"Teacher FrozenTest evaluation: {json.dumps(t_frozen)}", flush=True)
        teacher_meta = {
            "teacher_encoder": args.teacher_encoder,
            "teacher_dev_metrics": t_cal,
            "teacher_frozen_metrics": t_frozen,
            "distill_alpha": args.distill_alpha,
            "distill_temp": args.distill_temp,
        }
        if args.teacher_out_dir:
            export_bundle(
                teacher_model,
                f"{args.model_id}-teacher",
                args.teacher_encoder,
                t_cal,
                t_frozen,
                Path(args.teacher_out_dir),
            )
            teacher_model.to(device)

        teacher_model.eval()
        for param in teacher_model.parameters():
            param.requires_grad_(False)
        if use_amp and device.type == "cuda":
            teacher_model.to(dtype=amp_dtype)
        if device.type == "cuda":
            torch.cuda.empty_cache()
        print(
            f"=== Phase B: Distilling `{args.teacher_encoder}` -> Student `{args.encoder}` "
            f"(alpha={args.distill_alpha}, T={args.distill_temp}) ===",
            flush=True,
        )

    model = TwoHeadGector(
        args.encoder,
        len(vocab),
        args.truncate_layers,
        grad_checkpointing=args.grad_checkpointing,
    ).to(device)
    run_stage(model, stage1_rows, args.stage1_epochs, args.lr, "stage1-synthetic", args.batch_size, grad_accum, teacher_model)
    run_stage(model, stage2_rows, args.stage2_epochs, args.lr * 0.5, "stage2-hard", args.batch_size, grad_accum, teacher_model)
    run_stage(model, train_rows, args.stage3_epochs, args.lr * 0.25, "stage3-precision", args.batch_size, grad_accum, teacher_model)

    best_cal = calibrate_on_dev(
        model,
        tokenizer,
        dev_rows,
        tag_to_id,
        device,
        args.max_length,
        args.dev_eval_limit,
        eval_batch_size=eval_bs,
        use_amp=use_amp,
        amp_dtype=amp_dtype,
    )
    print(f"Dev calibration: {json.dumps(best_cal)}", flush=True)
    frozen_metrics = evaluate_split_with_calibration(
        model,
        tokenizer,
        frozen_rows,
        tag_to_id,
        device,
        args.max_length,
        args.dev_eval_limit,
        best_cal["keep_bias"],
        best_cal["min_error_prob"],
        min_edit_confidence=best_cal.get("min_edit_confidence", 0.45),
        eval_batch_size=eval_bs,
        use_amp=use_amp,
        amp_dtype=amp_dtype,
    )
    print(f"FrozenTest evaluation: {json.dumps(frozen_metrics)}", flush=True)

    export_bundle(
        model,
        args.model_id,
        args.encoder,
        best_cal,
        frozen_metrics,
        Path(args.out_dir),
        extra_meta=teacher_meta or None,
    )
    del model
    if device.type == "cuda":
        torch.cuda.empty_cache()

    if args.fast_student_out_dir:
        fast_layers = max(1, int(args.fast_student_layers))
        fast_id = args.fast_student_model_id or f"{args.model_id}-fast-{fast_layers}l"
        print(
            f"=== Phase C: Distilling `{args.teacher_encoder or args.encoder}` -> Fast {fast_layers}L Student `{fast_id}` ===",
            flush=True,
        )
        fast_model = TwoHeadGector(
            args.encoder,
            len(vocab),
            fast_layers,
            grad_checkpointing=args.grad_checkpointing,
        ).to(device)
        fast_lr = args.lr * 1.15
        run_stage(fast_model, stage1_rows, args.stage1_epochs, fast_lr, "fast-s1", args.batch_size, grad_accum, teacher_model)
        run_stage(fast_model, stage2_rows, args.stage2_epochs, fast_lr * 0.5, "fast-s2", args.batch_size, grad_accum, teacher_model)
        run_stage(fast_model, train_rows, args.stage3_epochs, fast_lr * 0.25, "fast-s3", args.batch_size, grad_accum, teacher_model)
        if teacher_model is not None:
            del teacher_model
            teacher_model = None
            if device.type == "cuda":
                torch.cuda.empty_cache()
        fast_cal = calibrate_on_dev(
            fast_model,
            tokenizer,
            dev_rows,
            tag_to_id,
            device,
            args.max_length,
            args.dev_eval_limit,
            eval_batch_size=eval_bs,
            use_amp=use_amp,
            amp_dtype=amp_dtype,
        )
        print(f"Fast-{fast_layers}L Dev calibration: {json.dumps(fast_cal)}", flush=True)
        fast_frozen = evaluate_split_with_calibration(
            fast_model,
            tokenizer,
            frozen_rows,
            tag_to_id,
            device,
            args.max_length,
            args.dev_eval_limit,
            fast_cal["keep_bias"],
            fast_cal["min_error_prob"],
            min_edit_confidence=fast_cal.get("min_edit_confidence", 0.45),
            eval_batch_size=eval_bs,
            use_amp=use_amp,
            amp_dtype=amp_dtype,
        )
        print(f"Fast-{fast_layers}L FrozenTest evaluation: {json.dumps(fast_frozen)}", flush=True)
        export_bundle(
            fast_model,
            fast_id,
            args.encoder,
            fast_cal,
            fast_frozen,
            Path(args.fast_student_out_dir),
            extra_meta=teacher_meta or None,
        )
        del fast_model

    if teacher_model is not None:
        del teacher_model
        if device.type == "cuda":
            torch.cuda.empty_cache()


@dataclass(frozen=True)
class _CachedRowPred:
    src_tokens: list[str]
    tgt_tokens: list[str]
    ref_edits: frozenset[tuple[int, int, str]]
    # Each entry: (w_id, gold_id, p_keep, alt_id, p_alt)
    word_entries: list[tuple[int, int, float, int, float]]
    sent_err: float


def _tokenize_target_matching_source(row: SampleRow) -> list[str]:
    if row.src and row.src == row.tgt:
        return list(row.tokens)
    if not row.tgt:
        return apply_edit_tags_to_tokens(row.tokens, row.tags)
    if (
        row.src
        and _TOKEN_HYPHEN_RE.findall(row.src) == row.tokens
        and _TOKEN_RE.findall(row.src) != row.tokens
    ):
        return _TOKEN_HYPHEN_RE.findall(row.tgt)
    return _TOKEN_RE.findall(row.tgt)


def _row_target_tokens(row: SampleRow, multi_pass: bool = False) -> list[str]:
    if multi_pass and row.tgt:
        return _tokenize_target_matching_source(row)
    if len(row.tags) == len(row.tokens) + 1:
        return apply_edit_tags_to_tokens(row.tokens, row.tags)
    return _tokenize_target_matching_source(row)


def _collect_top1_predictions(
    model: Any,
    tokenizer: Any,
    rows: list[SampleRow],
    tag_to_id: dict[str, int],
    device: Any,
    max_length: int,
    limit: int,
    eval_batch_size: int = 64,
    use_amp: bool = False,
    amp_dtype: Any = None,
) -> list[_CachedRowPred]:
    """Collects compact `(w_id, gold_id, keep_prob, best_alt_id, best_alt_prob)` per word in fast batches."""
    import torch

    subset = rows[:limit] if limit > 0 else rows
    cached: list[_CachedRowPred] = []
    model.eval()
    if amp_dtype is None:
        amp_dtype = torch.float16
    with torch.no_grad():
        for start in range(0, len(subset), max(1, eval_batch_size)):
            chunk = subset[start : start + eval_batch_size]
            words_batch = [["$START", *row.tokens] for row in chunk]
            enc = tokenizer(
                words_batch,
                is_split_into_words=True,
                return_tensors="pt",
                padding=True,
                truncation=True,
                max_length=max_length,
            )
            input_ids = enc["input_ids"].to(torch.int32).to(device, non_blocking=True)
            attn_mask = enc["attention_mask"].to(torch.int32).to(device, non_blocking=True)
            with torch.amp.autocast("cuda", dtype=amp_dtype, enabled=(use_amp and device.type == "cuda")):
                edit_logits, det_probs = model(input_ids, attn_mask)
            probs_batch = torch.softmax(edit_logits.float(), dim=-1)
            keep_probs_batch = probs_batch[:, :, 0].cpu().tolist()
            if probs_batch.shape[-1] > 1:
                alt_probs_t, alt_ids_t = torch.max(probs_batch[:, :, 1:], dim=-1)
                alt_probs_batch = alt_probs_t.cpu().tolist()
                alt_ids_batch = (alt_ids_t + 1).cpu().tolist()
            else:
                alt_probs_batch = [[0.0] * probs_batch.shape[1] for _ in chunk]
                alt_ids_batch = [[0] * probs_batch.shape[1] for _ in chunk]
            dets_batch = det_probs.float().squeeze(-1).cpu().tolist()

            for b_idx, row in enumerate(chunk):
                word_ids = enc.word_ids(batch_index=b_idx)
                keep_probs = keep_probs_batch[b_idx]
                alt_probs = alt_probs_batch[b_idx]
                alt_ids = alt_ids_batch[b_idx]
                dets = dets_batch[b_idx]
                word_entries: list[tuple[int, int, float, int, float]] = []
                sent_err = 0.0
                seen: set[int] = set()
                max_slots = len(row.tokens) + 1
                for pos, w_id in enumerate(word_ids):
                    if w_id is None or w_id in seen or w_id >= max_slots:
                        continue
                    seen.add(w_id)
                    gold = tag_to_id.get(row.tags[w_id], 0) if w_id < len(row.tags) else 0
                    word_entries.append((w_id, gold, float(keep_probs[pos]), int(alt_ids[pos]), float(alt_probs[pos])))
                    sent_err = max(sent_err, float(dets[pos]))
                src_tokens = list(row.tokens)
                tgt_tokens = _row_target_tokens(row, multi_pass=False)
                ref_edits = frozenset(extract_token_edits(src_tokens, tgt_tokens))
                cached.append(
                    _CachedRowPred(
                        src_tokens=src_tokens,
                        tgt_tokens=tgt_tokens,
                        ref_edits=ref_edits,
                        word_entries=word_entries,
                        sent_err=sent_err,
                    )
                )
    return cached


def _score_cached(
    cached: list[_CachedRowPred],
    id_to_tag: dict[int, str],
    kb: float,
    mep: float,
    min_edit_confidence: float = 0.45,
    span_cache: list[dict[tuple[tuple[int, int], ...], tuple[int, int, int]]] | None = None,
) -> dict[str, Any]:
    """Scores cached predictions on ERRANT edit-span F0.5 (`precision`/`recall`/`f05`) and token-level reference metrics."""
    span_tp = span_fp = span_fn = 0
    tok_tp = tok_fp = tok_fn = 0

    for row_idx, item in enumerate(cached):
        gated = item.sent_err < mep
        active_edits: list[tuple[int, int]] = []
        for w_id, gold, p_keep, alt_id, p_alt in item.word_entries:
            if gated or p_keep + kb >= p_alt or p_alt < min_edit_confidence:
                pred = 0
            else:
                pred = alt_id
                if pred != 0:
                    active_edits.append((w_id, pred))
            if pred != 0 and pred == gold:
                tok_tp += 1
            elif pred != 0 and pred != gold:
                tok_fp += 1
                if gold != 0:
                    tok_fn += 1
            elif pred == 0 and gold != 0:
                tok_fn += 1

        if not active_edits:
            span_fn += len(item.ref_edits)
            continue

        edit_key = tuple(active_edits)
        row_memo = span_cache[row_idx] if span_cache is not None else None
        cached_counts = row_memo.get(edit_key) if row_memo is not None else None
        if cached_counts is None:
            pred_tags = ["$KEEP"] * (len(item.src_tokens) + 1)
            for w_id, pred_id in active_edits:
                if 0 <= w_id < len(pred_tags):
                    pred_tags[w_id] = id_to_tag.get(pred_id, "$KEEP")
            hyp_tokens = apply_edit_tags_to_tokens(item.src_tokens, pred_tags)
            if hyp_tokens == item.src_tokens:
                cached_counts = (0, 0, len(item.ref_edits))
            else:
                hyp_edits = extract_token_edits(item.src_tokens, hyp_tokens)
                r_tp = len(hyp_edits & item.ref_edits)
                r_fp = len(hyp_edits - item.ref_edits)
                r_fn = len(item.ref_edits - hyp_edits)
                cached_counts = (r_tp, r_fp, r_fn)
            if row_memo is not None:
                row_memo[edit_key] = cached_counts
        span_tp += cached_counts[0]
        span_fp += cached_counts[1]
        span_fn += cached_counts[2]

    span_prec, span_rec, span_f05 = compute_f05(span_tp, span_fp, span_fn)
    tok_prec, tok_rec, tok_f05 = compute_f05(tok_tp, tok_fp, tok_fn)
    return {
        "keep_bias": kb,
        "min_error_prob": mep,
        "min_edit_confidence": min_edit_confidence,
        "precision": round(span_prec, 4),
        "recall": round(span_rec, 4),
        "f05": round(span_f05, 4),
        "edit_tp": span_tp,
        "edit_fp": span_fp,
        "edit_fn": span_fn,
        "token_precision": round(tok_prec, 4),
        "token_recall": round(tok_rec, 4),
        "token_f05": round(tok_f05, 4),
        "evaluated": len(cached),
    }


def _select_best_calibration(
    cached: list[_CachedRowPred],
    id_to_tag: dict[int, str],
) -> dict[str, Any]:
    """Grid-searches `(keep_bias, min_error_prob, min_edit_confidence)` maximizing ERRANT edit-span F0.5."""
    if not cached:
        return {
            "keep_bias": 0.25,
            "min_error_prob": 0.45,
            "min_edit_confidence": 0.45,
            "precision": 0.0,
            "recall": 0.0,
            "f05": 0.0,
            "edit_tp": 0,
            "edit_fp": 0,
            "edit_fn": 0,
            "token_precision": 0.0,
            "token_recall": 0.0,
            "token_f05": 0.0,
            "evaluated": 0,
        }

    span_cache: list[dict[tuple[tuple[int, int], ...], tuple[int, int, int]]] = [{} for _ in cached]
    best: dict[str, Any] = {
        "keep_bias": 0.25,
        "min_error_prob": 0.45,
        "min_edit_confidence": 0.45,
        "precision": 0.0,
        "recall": 0.0,
        "f05": -1.0,
        "evaluated": len(cached),
    }
    for kb in (0.25, 0.40, 0.50, 0.60, 0.68, 0.75, 0.80, 0.84, 0.88, 0.92):
        for mep in (0.45, 0.60, 0.70, 0.75, 0.80, 0.85, 0.88, 0.91):
            for mec in (0.40, 0.45, 0.52, 0.60):
                cand = _score_cached(cached, id_to_tag, kb, mep, mec, span_cache=span_cache)
                if cand["f05"] > best["f05"] or (cand["f05"] == best["f05"] and cand["precision"] > best["precision"]):
                    best = cand
    return best


def calibrate_on_dev(
    model: Any,
    tokenizer: Any,
    dev_rows: list[SampleRow],
    tag_to_id: dict[str, int],
    device: Any,
    max_length: int,
    limit: int,
    eval_batch_size: int = 64,
    use_amp: bool = False,
    amp_dtype: Any = None,
) -> dict[str, Any]:
    """Grid-searches `(keep_bias, min_error_prob, min_edit_confidence)` strictly on `Dev` to maximize ERRANT edit-span F0.5."""
    cached = _collect_top1_predictions(
        model,
        tokenizer,
        dev_rows,
        tag_to_id,
        device,
        max_length,
        limit,
        eval_batch_size=eval_batch_size,
        use_amp=use_amp,
        amp_dtype=amp_dtype,
    )
    id_to_tag = {idx: tag for tag, idx in tag_to_id.items()}
    return _select_best_calibration(cached, id_to_tag)


def evaluate_split_with_calibration(
    model: Any,
    tokenizer: Any,
    rows: list[SampleRow],
    tag_to_id: dict[str, int],
    device: Any,
    max_length: int,
    limit: int,
    keep_bias: float,
    min_error_prob: float,
    min_edit_confidence: float = 0.45,
    eval_batch_size: int = 64,
    use_amp: bool = False,
    amp_dtype: Any = None,
) -> dict[str, Any]:
    cached = _collect_top1_predictions(
        model,
        tokenizer,
        rows,
        tag_to_id,
        device,
        max_length,
        limit,
        eval_batch_size=eval_batch_size,
        use_amp=use_amp,
        amp_dtype=amp_dtype,
    )
    if not cached:
        return {
            "precision": 0.0,
            "recall": 0.0,
            "f05": 0.0,
            "edit_tp": 0,
            "edit_fp": 0,
            "edit_fn": 0,
            "token_precision": 0.0,
            "token_recall": 0.0,
            "token_f05": 0.0,
            "evaluated": 0,
        }
    id_to_tag = {idx: tag for tag, idx in tag_to_id.items()}
    return _score_cached(cached, id_to_tag, keep_bias, min_error_prob, min_edit_confidence)


def _decode_pass_tags(
    tokens: list[str],
    word_preds: list[tuple[int, float, int, float]],
    sent_err: float,
    id_to_tag: dict[int, str],
    keep_bias: float,
    min_error_prob: float,
    min_edit_confidence: float,
) -> tuple[list[str], dict[int, int]]:
    """Decodes one pass of GECToR tags matching Rust `decode_two_head_logits` gating."""
    pred_tags = ["$KEEP"] * (len(tokens) + 1)
    pred_ids: dict[int, int] = {}
    gated = sent_err < min_error_prob
    for w_id, p_keep, alt_id, p_alt in word_preds:
        if gated or p_keep + keep_bias >= p_alt or p_alt < min_edit_confidence:
            pred_id = 0
        else:
            pred_id = alt_id
        pred_ids[w_id] = pred_id
        if pred_id != 0 and 0 <= w_id < len(pred_tags):
            pred_tags[w_id] = id_to_tag.get(pred_id, "$KEEP")
    return pred_tags, pred_ids


def _evaluate_iterative_predictor(
    predict_pass: Any,
    rows: list[SampleRow],
    tag_to_id: dict[str, int],
    keep_bias: float,
    min_error_prob: float,
    min_edit_confidence: float = 0.45,
    max_iterations: int = 2,
) -> dict[str, Any]:
    """Evaluates an iterative multi-pass predictor (`1..4` passes) on ERRANT edit-span F0.5 + pass-1 token metrics."""
    iters = max(1, min(4, int(max_iterations)))
    id_to_tag = {idx: tag for tag, idx in tag_to_id.items()}
    span_tp = span_fp = span_fn = 0
    tok_tp = tok_fp = tok_fn = 0

    for row in rows:
        src_tokens = list(row.tokens)
        tgt_tokens = _row_target_tokens(row, multi_pass=True)
        cur_tokens = list(src_tokens)

        for pass_idx in range(iters):
            word_preds, sent_err = predict_pass(cur_tokens)
            pred_tags, pred_ids = _decode_pass_tags(
                cur_tokens,
                word_preds,
                sent_err,
                id_to_tag,
                keep_bias,
                min_error_prob,
                min_edit_confidence,
            )
            if pass_idx == 0:
                for w_id, pred in pred_ids.items():
                    if w_id >= len(row.tags):
                        continue
                    gold = tag_to_id.get(row.tags[w_id], 0)
                    if pred != 0 and pred == gold:
                        tok_tp += 1
                    elif pred != 0 and pred != gold:
                        tok_fp += 1
                        if gold != 0:
                            tok_fn += 1
                    elif pred == 0 and gold != 0:
                        tok_fn += 1

            if all(tag == "$KEEP" for tag in pred_tags):
                break
            next_tokens = apply_edit_tags_to_tokens(cur_tokens, pred_tags)
            if next_tokens == cur_tokens:
                break
            cur_tokens = next_tokens

        r_tp, r_fp, r_fn = score_edit_spans(src_tokens, cur_tokens, tgt_tokens)
        span_tp += r_tp
        span_fp += r_fp
        span_fn += r_fn

    span_prec, span_rec, span_f05 = compute_f05(span_tp, span_fp, span_fn)
    tok_prec, tok_rec, tok_f05 = compute_f05(tok_tp, tok_fp, tok_fn)
    return {
        "keep_bias": keep_bias,
        "min_error_prob": min_error_prob,
        "min_edit_confidence": min_edit_confidence,
        "max_iterations": iters,
        "precision": round(span_prec, 4),
        "recall": round(span_rec, 4),
        "f05": round(span_f05, 4),
        "edit_tp": span_tp,
        "edit_fp": span_fp,
        "edit_fn": span_fn,
        "token_precision": round(tok_prec, 4),
        "token_recall": round(tok_rec, 4),
        "token_f05": round(tok_f05, 4),
        "evaluated": len(rows),
    }


def evaluate_onnx_split(
    onnx_path: Path,
    tokenizer: Any,
    rows: list[SampleRow],
    tag_to_id: dict[str, int],
    max_length: int,
    limit: int,
    keep_bias: float,
    min_error_prob: float,
    min_edit_confidence: float = 0.45,
    max_iterations: int = 2,
) -> dict[str, Any] | None:
    """Runs iterative multi-pass exported ONNX inference via `onnxruntime` and scores ERRANT edit-span F0.5."""
    try:
        import numpy as np
        import onnxruntime as ort
    except ImportError:
        return None

    subset = rows[:limit] if limit > 0 else rows
    if not subset:
        return None
    sess = ort.InferenceSession(str(onnx_path), providers=["CPUExecutionProvider"])

    def _predict_onnx_pass(cur_tokens: list[str]) -> tuple[list[tuple[int, float, int, float]], float]:
        words = ["$START", *cur_tokens]
        enc = tokenizer(words, is_split_into_words=True, truncation=True, max_length=max_length)
        word_ids = enc.word_ids()
        ids_arr = np.array([enc["input_ids"]], dtype=np.int32)
        mask_arr = np.array([enc["attention_mask"]], dtype=np.int32)
        edit_logits, det_probs = sess.run(None, {"input_ids": ids_arr, "attention_mask": mask_arr})
        logits = edit_logits[0]
        logits = logits - logits.max(axis=-1, keepdims=True)
        exps = np.exp(logits)
        probs = exps / exps.sum(axis=-1, keepdims=True)
        dets = det_probs[0].reshape(-1)
        word_preds: list[tuple[int, float, int, float]] = []
        sent_err = 0.0
        seen: set[int] = set()
        max_slots = len(cur_tokens) + 1
        for pos, w_id in enumerate(word_ids):
            if w_id is None or w_id in seen or w_id >= max_slots:
                continue
            seen.add(w_id)
            p_keep = float(probs[pos, 0])
            if probs.shape[-1] > 1:
                alt_rel = int(np.argmax(probs[pos, 1:]))
                alt_id = alt_rel + 1
                p_alt = float(probs[pos, alt_id])
            else:
                alt_id, p_alt = 0, 0.0
            word_preds.append((w_id, p_keep, alt_id, p_alt))
            sent_err = max(sent_err, float(dets[pos]))
        return word_preds, sent_err

    return _evaluate_iterative_predictor(
        _predict_onnx_pass,
        subset,
        tag_to_id,
        keep_bias,
        min_error_prob,
        min_edit_confidence=min_edit_confidence,
        max_iterations=max_iterations,
    )


def benchmark_onnx_cpu_latency(onnx_path: Path, iterations: int = 30, budget_ms: float = 300.0) -> None:
    """Measures CPU p50/p95 ONNX Runtime inference latency for exported two-head models (Phase 4)."""
    import time

    try:
        import numpy as np
        import onnxruntime as ort
    except ImportError as exc:
        print(f"warning: onnxruntime/numpy unavailable for ONNX CPU benchmark ({exc})")
        return

    sess = ort.InferenceSession(str(onnx_path), providers=["CPUExecutionProvider"])
    input_ids = np.ones((1, 32), dtype=np.int32)
    attention_mask = np.ones((1, 32), dtype=np.int32)
    sess.run(None, {"input_ids": input_ids, "attention_mask": attention_mask})
    samples_ms: list[float] = []
    for _ in range(max(5, iterations)):
        t0 = time.perf_counter()
        sess.run(None, {"input_ids": input_ids, "attention_mask": attention_mask})
        samples_ms.append((time.perf_counter() - t0) * 1000.0)
    samples_ms.sort()
    p50 = samples_ms[len(samples_ms) // 2]
    p95 = samples_ms[min(len(samples_ms) - 1, int(len(samples_ms) * 0.95))]
    status = "PASS" if p95 < budget_ms else "OVER_BUDGET"
    print(f"ONNX CPU latency ({onnx_path.name}, n={len(samples_ms)}): p50={p50:.2f}ms p95={p95:.2f}ms budget={budget_ms:.1f}ms [{status}]")


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="GrammarCraft specialized PT-BR / EN GECToR Transformer -> ONNX INT8 trainer")
    parser.add_argument("--dataset", required=True, help="Path to Phase 2 / synthetic JSONL dataset")
    parser.add_argument(
        "--encoder",
        default="neuralmind/bert-base-portuguese-cased",
        choices=sorted(PERMISSIVE_ENCODERS),
        help="Permissive WordPiece HuggingFace encoder (MIT / Apache-2.0; BERT/DistilBERT/Electra only)",
    )
    parser.add_argument("--lang", default=None, help="Override language tag (e.g. pt-BR or en-US)")
    parser.add_argument("--model-id", default="grammarcraft-gector-pt-br", help="Manifest model id")
    parser.add_argument("--out-dir", default="out-gector-onnx", help="Output bundle directory")
    parser.add_argument("--truncate-layers", type=int, default=6, help="Keep N transformer layers (0 = keep all; 6 recommended for ~65 MB INT8)")
    parser.add_argument("--max-vocab", type=int, default=5000, help="Maximum GECToR edit tag vocabulary size")
    parser.add_argument("--min-tag-freq", type=int, default=2, help="Minimum edit tag frequency in Train split")
    parser.add_argument("--batch-size", type=int, default=32, help="Mini-batch size")
    parser.add_argument("--grad-accum-steps", type=int, default=1, help="Gradient accumulation steps (effective batch = batch_size * grad_accum_steps)")
    parser.add_argument("--num-workers", type=int, default=2, help="DataLoader worker processes")
    parser.add_argument(
        "--precision",
        default="auto",
        choices=["auto", "bf16", "fp16", "fp32"],
        help="Mixed precision mode (auto selects BF16+TF32 on A100/L4/H100, FP16 on T4)",
    )
    parser.add_argument("--warmup-ratio", type=float, default=0.1, help="Linear LR warmup fraction before cosine decay")
    parser.add_argument("--label-smoothing", type=float, default=0.0, help="Cross-entropy label smoothing (e.g. 0.02)")
    parser.add_argument("--pretokenize-ram", action="store_true", help="Pre-tokenize entire train split into system RAM once")
    parser.add_argument("--grad-checkpointing", action="store_true", help="Enable gradient checkpointing on encoder")
    parser.add_argument("--teacher-encoder", default=None, choices=sorted(PERMISSIVE_ENCODERS), help="Optional larger teacher encoder for top-32 KL distillation")
    parser.add_argument("--teacher-batch-size", type=int, default=0, help="Teacher mini-batch size (0 = batch_size // 2)")
    parser.add_argument("--teacher-grad-accum", type=int, default=0, help="Teacher gradient accumulation steps")
    parser.add_argument("--teacher-lr", type=float, default=0.0, help="Teacher learning rate (0 = 0.65 * lr)")
    parser.add_argument("--teacher-stage1-epochs", type=int, default=2)
    parser.add_argument("--teacher-stage2-epochs", type=int, default=1)
    parser.add_argument("--teacher-stage3-epochs", type=int, default=1)
    parser.add_argument("--distill-alpha", type=float, default=0.45, help="Weight of teacher top-K KL + detect KD loss")
    parser.add_argument("--distill-temp", type=float, default=2.0, help="Distillation softmax temperature")
    parser.add_argument("--distill-top-k", type=int, default=32, help="Top-K teacher logits for KL distillation")
    parser.add_argument("--keep-class-weight", type=float, default=0.35, help="Cross-entropy weight for $KEEP class (index 0)")
    parser.add_argument("--teacher-out-dir", default=None, help="Optional output dir to also export the 24-layer teacher INT8 ONNX bundle")
    parser.add_argument("--fast-student-out-dir", default=None, help="Optional output dir to also distill a fast truncated student (e.g. 6L) from the same teacher")
    parser.add_argument("--fast-student-layers", type=int, default=6, help="Layer count for optional --fast-student-out-dir (default: 6)")
    parser.add_argument("--fast-student-model-id", default=None, help="Optional model_id for fast student bundle")
    parser.add_argument("--stage1-epochs", type=int, default=2)
    parser.add_argument("--stage2-epochs", type=int, default=1)
    parser.add_argument("--stage3-epochs", type=int, default=1)
    parser.add_argument("--lr", type=float, default=5e-5)
    parser.add_argument("--max-length", type=int, default=96)
    parser.add_argument("--max-iterations", type=int, default=4, help="Default iterative passes stored in gector_meta.json (1..4)")
    parser.add_argument("--verify-edits", action="store_true", help="Enable test-time error-drop verification in gector_meta.json")
    parser.add_argument("--dev-eval-limit", type=int, default=2000, help="Max Dev/Frozen rows for calibration & evaluation")
    parser.add_argument("--quantize-int8", action="store_true")
    parser.add_argument("--keep-fp32", action="store_true", help="Keep FP32 .onnx alongside INT8 .onnx")
    parser.add_argument("--benchmark-onnx", action="store_true")
    parser.add_argument("--benchmark-iterations", type=int, default=30)
    parser.add_argument("--budget-ms", type=float, default=300.0)
    parser.add_argument("--cpu", action="store_true")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> None:
    args = parse_args(argv)
    # Fail fast upfront BEFORE downloading weights or running training.
    validate_wordpiece_encoder(args.encoder)
    if args.teacher_encoder:
        validate_wordpiece_encoder(args.teacher_encoder)
    train_and_export_onnx(args)


if __name__ == "__main__":
    main()
