#!/usr/bin/env python3
"""Stdlib-only unittest suite for GrammarCraft training & benchmark pipelines.

Must pass with zero external pip dependencies:
    python3 -m unittest discover -s training/tests -v
"""

from __future__ import annotations

import argparse
import contextlib
import gzip
import hashlib
import io
import json
import random
import re
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
TRAINING_DIR = REPO_ROOT / "training"
BENCHMARKS_DIR = REPO_ROOT / "benchmarks"

for _p in (str(TRAINING_DIR), str(BENCHMARKS_DIR)):
    if _p not in sys.path:
        sys.path.insert(0, _p)

import build_ptbr_human_10k as bench10k  # noqa: E402
import pt_br_multisource_collector as collector  # noqa: E402
import synthetic_corpus_builder as builder  # noqa: E402
import train_gector_onnx as trainer  # noqa: E402


class TestCarolinaLicenseAndCollector(unittest.TestCase):
    """License compliance gates, XML namespace parsing, and text strippers."""

    def test_is_permissive_carolina_source_license_accepts_permissive(self) -> None:
        accepted_cases = [
            (["CC-BY-4.0"], "CC-BY"),
            (["CC BY 4.0"], "CC-BY"),
            (["CC-BY-3.0"], "CC-BY"),
            (["CC-BY-2.0"], "CC-BY"),
            (["https://creativecommons.org/licenses/by/4.0/"], "CC-BY"),
            (["CC BY-SA 4.0"], "CC-BY-SA"),
            (["CC-BY-SA-4.0"], "CC-BY-SA"),
            (["https://creativecommons.org/licenses/by-sa/4.0/"], "CC-BY-SA"),
            (["CC0"], "CC0-1.0"),
            (["CC0-1.0"], "CC0-1.0"),
            (["https://creativecommons.org/publicdomain/zero/1.0/"], "CC0-1.0"),
            (["Public Domain"], "Public-Domain"),
            (["Domínio Público"], "Public-Domain"),
            (["https://creativecommons.org/publicdomain/mark/1.0/"], "Public-Domain"),
            (["Lei nº 9.610/1998 Art. 8 IV"], "PD-BR-Law-9610-Art8"),
            (["http://www.planalto.gov.br/ccivil_03/leis/l9610.htm"], "PD-BR-Law-9610-Art8"),
        ]
        for license_texts, expected_label in accepted_cases:
            with self.subTest(license_texts=license_texts):
                allowed, label = collector.is_permissive_carolina_source_license(license_texts)
                self.assertTrue(allowed, f"Expected permissive license to be accepted: {license_texts}")
                self.assertEqual(label, expected_label)

    def test_is_permissive_carolina_source_license_rejects_restricted_and_unknown(self) -> None:
        rejected_cases = [
            (["CC-BY-NC-4.0"], "rejected_nc_or_restricted"),
            (["CC BY-NC-SA 4.0"], "rejected_nc_or_restricted"),
            (["CC BY-NC-SA"], "rejected_nc_or_restricted"),
            (["https://creativecommons.org/licenses/by-nc/4.0/"], "rejected_nc_or_restricted"),
            (["https://creativecommons.org/licenses/by-nc-sa/4.0/"], "rejected_nc_or_restricted"),
            (["CC-BY-ND-4.0"], "rejected_nc_or_restricted"),
            (["NonCommercial use only"], "rejected_nc_or_restricted"),
            (["Uso não comercial"], "rejected_nc_or_restricted"),
            (["GPL-3.0"], "rejected_nc_or_restricted"),
            (["LGPL-2.1"], "rejected_nc_or_restricted"),
            (["AGPL-3.0"], "rejected_nc_or_restricted"),
            (["All rights reserved"], "rejected_nc_or_restricted"),
            (["Todos os direitos reservados"], "rejected_nc_or_restricted"),
            # Mixed permissive + forbidden must still be strictly rejected.
            (["CC-BY-4.0", "All rights reserved"], "rejected_nc_or_restricted"),
            (["CC-BY-SA-4.0", "CC-BY-NC-4.0"], "rejected_nc_or_restricted"),
            ([], "no_source_license_tag"),
            ([""], "empty_source_license"),
            (["   \t\n  "], "empty_source_license"),
            (["Custom Proprietary License v1"], "unverified_custom_license"),
            (["Unknown"], "unverified_custom_license"),
        ]
        for license_texts, expected_reason in rejected_cases:
            with self.subTest(license_texts=license_texts):
                allowed, reason = collector.is_permissive_carolina_source_license(license_texts)
                self.assertFalse(allowed, f"Expected restricted/unknown license to be rejected: {license_texts}")
                self.assertEqual(reason, expected_reason)

    def test_extract_carolina_source_license_texts_handles_xml_namespaces_and_ignores_header_license(self) -> None:
        # 1. Prefixed namespace (`ns0:`) where TEI publicationStmt is CC-BY-SA-4.0
        #    but `<sourceDesc>` has CC-BY-NC-4.0 (must inspect ONLY sourceDesc!).
        xml_prefixed_nc = """
        <ns0:TEI xmlns:ns0="http://www.tei-c.org/ns/1.0">
          <ns0:teiHeader>
            <ns0:fileDesc>
              <ns0:publicationStmt>
                <ns0:availability>
                  <ns0:licence target="https://creativecommons.org/licenses/by-sa/4.0/">CC-BY-SA-4.0</ns0:licence>
                </ns0:availability>
              </ns0:publicationStmt>
              <ns0:sourceDesc>
                <ns0:bibl>
                  <ns0:availability>
                    <ns0:licence target="https://creativecommons.org/licenses/by-nc/4.0/">CC BY-NC 4.0</ns0:licence>
                  </ns0:availability>
                </ns0:bibl>
              </ns0:sourceDesc>
            </ns0:fileDesc>
          </ns0:teiHeader>
        </ns0:TEI>
        """
        root_nc = ET.fromstring(xml_prefixed_nc)
        texts_nc = collector.extract_carolina_source_license_texts(root_nc)
        self.assertEqual(len(texts_nc), 1)
        self.assertIn("by-nc/4.0", texts_nc[0])
        self.assertNotIn("by-sa/4.0", texts_nc[0])
        allowed, reason = collector.is_permissive_carolina_source_license(texts_nc)
        self.assertFalse(allowed)
        self.assertEqual(reason, "rejected_nc_or_restricted")

        # 2. Default TEI namespace with American `<license>` tag & permissive target URL.
        xml_default_ns_ok = """
        <TEI xmlns="http://www.tei-c.org/ns/1.0">
          <teiHeader>
            <fileDesc>
              <sourceDesc>
                <bibl>
                  <license target="https://creativecommons.org/licenses/by/4.0/">
                    Creative Commons <hi>Attribution 4.0</hi>
                  </license>
                </bibl>
              </sourceDesc>
            </fileDesc>
          </teiHeader>
        </TEI>
        """
        root_ok = ET.fromstring(xml_default_ns_ok)
        texts_ok = collector.extract_carolina_source_license_texts(root_ok)
        self.assertEqual(len(texts_ok), 1)
        self.assertIn("https://creativecommons.org/licenses/by/4.0/", texts_ok[0])
        self.assertIn("Attribution 4.0", texts_ok[0])
        allowed, label = collector.is_permissive_carolina_source_license(texts_ok)
        self.assertTrue(allowed)
        self.assertEqual(label, "CC-BY")

        # 3. Missing `<license>` inside `<sourceDesc>` returns empty list and fails gate.
        xml_missing = """
        <TEI xmlns="http://www.tei-c.org/ns/1.0">
          <teiHeader>
            <fileDesc>
              <publicationStmt>
                <licence>CC-BY-4.0</licence>
              </publicationStmt>
              <sourceDesc><p>Sem licença declarada.</p></sourceDesc>
            </fileDesc>
          </teiHeader>
        </TEI>
        """
        texts_missing = collector.extract_carolina_source_license_texts(ET.fromstring(xml_missing))
        self.assertEqual(texts_missing, [])
        allowed, reason = collector.is_permissive_carolina_source_license(texts_missing)
        self.assertFalse(allowed)
        self.assertEqual(reason, "no_source_license_tag")

    def test_normalize_and_filter_sentence(self) -> None:
        clean = collector.normalize_and_filter_sentence("  O relatório   foi revisado com atenção hoje.  ")
        self.assertEqual(clean, "O relatório foi revisado com atenção hoje.")

        rejected = [
            "Curta demais.",  # too short (<18 chars)
            "o relatório foi revisado com atenção hoje.",  # lowercase start
            "O relatório foi revisado com atenção hoje",  # missing terminal punctuation
            "Veja detalhes em https://example.com/doc agora.",  # URL
            "Contato direto via usuario@example.com hoje.",  # @ symbol
            "Texto com {{template}} ou [[link]] quebrado.",  # markup brackets
            "ESTE TEXTO INTEIRO ESTÁ EM MAIÚSCULAS AGORA!",  # ALL CAPS shout
            "12345 67890 12345 67890 99999.",  # digit-dominated
            "Apenas superpalavras.",  # 3 tokens (< min_tokens=4) despite >= 18 chars
            "Palavra grande.",  # too few tokens & too short
        ]
        for s in rejected:
            with self.subTest(sent=s):
                self.assertIsNone(collector.normalize_and_filter_sentence(s))

        # Explicit 3-token check (> 18 chars so length passes, token count fails).
        self.assertIsNone(collector.normalize_and_filter_sentence("Inconstitucionalissimamente!"))

    def test_extract_sentences_from_text(self) -> None:
        raw = (
            "A equipe entregou o relatório completo ontem. "
            "curta. "
            "Nós vamos revisar os próximos passos amanhã!"
        )
        sents = list(collector.extract_sentences_from_text(raw))
        self.assertEqual(
            sents,
            [
                "A equipe entregou o relatório completo ontem.",
                "Nós vamos revisar os próximos passos amanhã!",
            ],
        )

    def test_strip_wikitext(self) -> None:
        raw = (
            "<!-- comentário oculto -->\n"
            "== Introdução ==\n"
            "{{Info/Cidade|nome={{PAGENAME}}|pais=Brasil}}\n"
            "[[Arquivo:Mapa_Brasil.png|thumb|Legenda]]\n"
            "{| class='wikitable'\n| Col1 || Col2\n|}\n"
            "O '''Brasil''' é um [[país]] da [[América do Sul|região sul-americana]]<ref>Fonte 1</ref>.\n"
            "Veja o [https://example.org guia oficial] para viajar bem.\n"
            "* Item de lista ignorado\n"
            "[[Categoria:Países]]\n"
        )
        cleaned = collector.strip_wikitext(raw)
        self.assertIn("O Brasil é um país da região sul-americana", cleaned)
        self.assertIn("Veja o guia oficial para viajar bem.", cleaned)
        for forbidden in ("comentário", "Introdução", "PAGENAME", "Arquivo:", "wikitable", "Fonte 1", "Item de lista", "Categoria:"):
            self.assertNotIn(forbidden, cleaned)

    def test_strip_markdown(self) -> None:
        raw = (
            "---\n"
            "title: Guia Rápido\n"
            "license: MIT\n"
            "---\n"
            "# Título Principal\n"
            "import React from 'react';\n"
            "export default function App() {}\n"
            "![Banner](https://example.com/banner.png)\n"
            "```python\n"
            "print('não deve aparecer')\n"
            "```\n"
            "Use **componentes** com [documentação oficial](https://example.org) e `código` limpo.\n"
            "> A revisão contínua melhora a clareza do texto.\n"
            "- Item de lista removido\n"
            "<div>Texto dentro de tag simples.</div>\n"
        )
        cleaned = collector.strip_markdown(raw)
        self.assertIn("Use componentes com documentação oficial e  limpo.", cleaned)
        self.assertIn("A revisão contínua melhora a clareza do texto.", cleaned)
        self.assertIn("Texto dentro de tag simples.", cleaned)
        for forbidden in ("title:", "Título Principal", "import React", "export default", "Banner", "não deve aparecer", "`código`", "Item de lista"):
            self.assertNotIn(forbidden, cleaned)

    def test_load_excluded_hashes_supports_plain_and_gzip_jsonl(self) -> None:
        with tempfile.TemporaryDirectory() as tmpdir:
            plain = Path(tmpdir) / "bench.jsonl"
            gz = Path(tmpdir) / "bench.jsonl.gz"

            s1 = "Nós revisamos o documento ontem."
            s2 = "Voce nao enviou o relatorio."
            plain.write_text(json.dumps({"target": s1, "source": s2}) + "\n", encoding="utf-8")

            s3 = "Ela chegou à reunião pontualmente."
            with gzip.open(gz, "wt", encoding="utf-8") as fh:
                fh.write(json.dumps({"tgt": s3}) + "\n")

            seen: set[bytes] = set()
            with contextlib.redirect_stdout(io.StringIO()):
                loaded = collector.load_excluded_hashes([str(plain), str(gz)], seen)
            self.assertEqual(loaded, 3)
            for s in (s1, s2, s3):
                h = hashlib.blake2b(s.encode("utf-8"), digest_size=8).digest()
                self.assertIn(h, seen)


class TestSyntheticCorpusBuilder(unittest.TestCase):
    """License validation, detokenization, GECToR tags, corruptors, and leak-free splits."""

    def test_validate_license_accepts_permissive_and_rejects_restricted(self) -> None:
        for spdx in ("CC-BY-4.0", "CC-BY-SA-4.0", "MIT", "Apache-2.0", "CC0-1.0", "MIT OR Apache-2.0", "MULTI-PERMISSIVE"):
            with self.subTest(spdx=spdx):
                builder.validate_license(spdx)  # must not raise

        for bad in ("CC-BY-NC-4.0", "CC-BY-NC-SA-4.0", "GPL-3.0", "LGPL-2.1", "AGPL-3.0", "All rights reserved", "Proprietary", ""):
            with self.subTest(bad=bad):
                with self.assertRaises(SystemExit):
                    builder.validate_license(bad)

    def test_detokenize_punctuation_and_parenthesis_spacing(self) -> None:
        tokens = ["Olá", ",", "mundo", "(", "teste", "[", "100", "%", "]", ")", "!", "Tudo", "bem", "?"]
        self.assertEqual(builder.detokenize(tokens), "Olá, mundo (teste [100%])! Tudo bem?")

        en_sent = "They're ready (already): 95% complete, isn't it?"
        self.assertEqual(builder.detokenize(builder.tokenize(en_sent)), en_sent)

    def test_infer_transform_tag_and_apply_tags_roundtrip(self) -> None:
        cases = [
            ("CASA", "casa", "$TRANSFORM_CASE_LOWER"),
            ("casa", "CASA", "$TRANSFORM_CASE_UPPER"),
            ("casa", "Casa", "$TRANSFORM_CASE_CAPITAL"),
            ("a", "à", "$TRANSFORM_PT_ADD_CRASIS"),
            ("A", "À", "$TRANSFORM_PT_ADD_CRASIS"),
            ("as", "às", "$TRANSFORM_PT_ADD_CRASIS"),
            ("à", "a", "$TRANSFORM_PT_DROP_CRASIS"),
            ("àquele", "aquele", "$TRANSFORM_PT_DROP_CRASIS"),
            ("livro", "livros", "$TRANSFORM_SUFFIX_ADD_S"),
            ("livros", "livro", "$TRANSFORM_SUFFIX_DROP_S"),
            ("flor", "flores", "$TRANSFORM_SUFFIX_ADD_ES"),
            ("flores", "flor", "$TRANSFORM_SUFFIX_DROP_ES"),
            ("fala", "falam", "$TRANSFORM_PT_ADD_M"),
            ("falam", "fala", "$TRANSFORM_PT_DROP_M"),
            ("coração", "corações", "$TRANSFORM_PT_PLURAL_AO"),
            ("corações", "coração", "$TRANSFORM_PT_SINGULAR_AO"),
            ("animal", "animais", "$TRANSFORM_PT_PLURAL_L"),
            ("papel", "papeis", "$TRANSFORM_PT_PLURAL_L"),
            ("farol", "farois", "$TRANSFORM_PT_PLURAL_L"),
            ("azul", "azuis", "$TRANSFORM_PT_PLURAL_L"),
            ("falou", "falaram", "$TRANSFORM_PT_VERB_3PL"),
            ("comeu", "comeram", "$TRANSFORM_PT_VERB_3PL"),
            ("partiu", "partiram", "$TRANSFORM_PT_VERB_3PL"),
        ]
        for src, tgt, expected_tag in cases:
            with self.subTest(src=src, tgt=tgt):
                tag = builder.infer_transform_tag(src, tgt)
                self.assertEqual(tag, expected_tag)
                reconstructed = builder.apply_tags_tokens([src], ["$KEEP", tag])
                self.assertEqual(reconstructed, [tgt])

    def test_extract_single_and_multi_pass_tags_alignment(self) -> None:
        # Clean identity -> all $KEEP
        clean_toks = builder.tokenize("O relatório está pronto.")
        self.assertEqual(builder.extract_single_pass_tags(clean_toks, clean_toks), ["$KEEP"] * (len(clean_toks) + 1))

        # Deletion (duplicated word)
        src_dup = builder.tokenize("O o relatório está pronto.")
        tgt_dup = builder.tokenize("O relatório está pronto.")
        tags_dup = builder.extract_single_pass_tags(src_dup, tgt_dup)
        self.assertIn("$DELETE", tags_dup)
        self.assertEqual(builder.apply_tags_tokens(src_dup, tags_dup), tgt_dup)

        # Insertion at $START and mid-sentence
        src_ins = builder.tokenize("relatório pronto.")
        tgt_ins = builder.tokenize("O relatório está pronto.")
        tags_ins = builder.extract_single_pass_tags(src_ins, tgt_ins)
        self.assertEqual(tags_ins[0], "$APPEND_O")
        self.assertEqual(builder.apply_tags_tokens(src_ins, tags_ins), tgt_ins)

        # Multi-pass 1->2 token split (`apartir` -> `a partir`)
        src_split = builder.tokenize("Começamos apartir de amanhã.")
        tgt_split = builder.tokenize("Começamos a partir de amanhã.")
        passes = builder.extract_multi_pass_tags(src_split, tgt_split, max_passes=2)
        self.assertGreaterEqual(len(passes), 1)
        cur = list(src_split)
        for p_tokens, p_tags in passes:
            self.assertEqual(cur, p_tokens)
            self.assertEqual(len(p_tags), len(p_tokens) + 1)
            cur = builder.apply_tags_tokens(p_tokens, p_tags)
        self.assertEqual(cur, tgt_split)

    def test_pt_br_targeted_corruptors_and_corrupt_sentence(self) -> None:
        rng = random.Random(42)

        # Nominal agreement
        toks = builder.tokenize("Os alunos entregaram os relatórios ontem.")
        self.assertTrue(builder.corrupt_pt_nominal_agreement(toks, rng))
        self.assertNotEqual(builder.detokenize(toks), "Os alunos entregaram os relatórios ontem.")

        # Verbal agreement
        toks = builder.tokenize("Eles foram para casa cedo.")
        self.assertTrue(builder.corrupt_pt_verbal_agreement(toks, rng))
        self.assertNotEqual(builder.detokenize(toks), "Eles foram para casa cedo.")

        # Crasis removal and forbidden crasis injection
        toks_rem = builder.tokenize("Fomos à reunião ontem.")
        self.assertTrue(builder.corrupt_pt_crasis(toks_rem, rng))
        self.assertEqual(builder.detokenize(toks_rem), "Fomos a reunião ontem.")

        toks_inj = builder.tokenize("Começamos a fazer o relatório.")
        self.assertTrue(builder.corrupt_pt_crasis(toks_inj, rng))
        self.assertEqual(builder.detokenize(toks_inj), "Começamos à fazer o relatório.")

        # Pronouns / regency
        toks_pron = builder.tokenize("Enviei o arquivo para eu revisar hoje.")
        self.assertTrue(builder.corrupt_pt_pronouns_regency(toks_pron, rng))
        self.assertEqual(builder.detokenize(toks_pron), "Enviei o arquivo para mim revisar hoje.")

        # Hard spelling
        toks_spell = builder.tokenize("Precisamos analisar esta exceção hoje.")
        self.assertTrue(builder.corrupt_pt_hard_spelling(toks_spell, rng))
        self.assertNotEqual(builder.detokenize(toks_spell), "Precisamos analisar esta exceção hoje.")

        # Full PT-BR corrupt_sentence pipeline
        pt_sentences = [
            "Nós vamos revisar os relatórios à tarde com certeza.",
            "Eles foram ao escritório para eu entregar a pesquisa.",
            "A gente vai analisar os dados mais tarde hoje.",
            "Você precisa enviar a exceção ao diretor agora.",
        ]
        changed = 0
        for s in pt_sentences:
            corrupted, kinds = builder.corrupt_sentence(s, "pt-BR", rng, max_ops=2)
            if corrupted != s:
                changed += 1
                self.assertTrue(kinds)
                passes = builder.extract_multi_pass_tags(builder.tokenize(corrupted), builder.tokenize(s), max_passes=2)
                self.assertGreaterEqual(len(passes), 1)
                for p_toks, p_tags in passes:
                    self.assertEqual(len(p_tags), len(p_toks) + 1)
        self.assertEqual(changed, len(pt_sentences))

    def test_en_corrupt_sentence(self) -> None:
        rng = random.Random(123)
        en_sentences = [
            "They are going to review their final report on time.",
            "She has a good plan and this is an important update.",
            "We were happy because the team should have finished early.",
            "There are many reasons to accept their proposal today.",
        ]
        changed = 0
        for s in en_sentences:
            corrupted, kinds = builder.corrupt_sentence(s, "en-US", rng, max_ops=2)
            if corrupted != s:
                changed += 1
                self.assertTrue(kinds)
                src_toks = builder.tokenize(corrupted)
                tgt_toks = builder.tokenize(s)
                tags = builder.extract_single_pass_tags(src_toks, tgt_toks)
                self.assertEqual(len(tags), len(src_toks) + 1)
        self.assertEqual(changed, len(en_sentences))

    def test_assign_split_is_deterministic_and_leak_free(self) -> None:
        sentences = [f"Esta é a frase de teste número {i} para validar divisões." for i in range(1000)]
        buckets: dict[str, set[str]] = {"train": set(), "dev": set(), "frozen_test": set()}

        for s in sentences:
            split1 = builder.assign_split(s)
            split2 = builder.assign_split(s)
            self.assertEqual(split1, split2, "assign_split must be deterministic")
            self.assertIn(split1, buckets)
            buckets[split1].add(s)

        # All three splits must be populated with expected approximate ratios (85 / 10 / 5).
        self.assertGreater(len(buckets["train"]), 750)
        self.assertGreater(len(buckets["dev"]), 40)
        self.assertGreater(len(buckets["frozen_test"]), 15)
        self.assertEqual(sum(len(v) for v in buckets.values()), len(sentences))

        # Strictly zero overlap between Train, Dev, and FrozenTest.
        self.assertEqual(buckets["train"] & buckets["dev"], set())
        self.assertEqual(buckets["train"] & buckets["frozen_test"], set())
        self.assertEqual(buckets["dev"] & buckets["frozen_test"], set())

    def test_build_dataset_end_to_end_zero_split_leakage(self) -> None:
        with tempfile.TemporaryDirectory() as tmpdir:
            in_path = Path(tmpdir) / "clean.txt"
            out_path = Path(tmpdir) / "out.jsonl"
            clean_lines = [
                f"Nós vamos revisar os relatórios número {i} à tarde com certeza."
                for i in range(60)
            ]
            in_path.write_text("\n".join(clean_lines) + "\n", encoding="utf-8")

            args = argparse.Namespace(
                lang="pt-BR",
                out=str(out_path),
                input=str(in_path),
                license="CC-BY-SA-4.0",
                max_sentences=60,
                variants=1,
                max_errors=2,
                iterative_passes=2,
                clean_keep_ratio=0.2,
                min_chars=18,
                max_chars=280,
                min_tokens=4,
                max_tokens=56,
                seed=20261202,
            )
            with contextlib.redirect_stdout(io.StringIO()):
                builder.build_dataset(args)
            self.assertTrue(out_path.exists())

            split_targets: dict[str, set[str]] = {"train": set(), "dev": set(), "frozen_test": set()}
            row_count = 0
            with out_path.open("r", encoding="utf-8") as fh:
                for line in fh:
                    row = json.loads(line)
                    row_count += 1
                    self.assertEqual(row["lang"], "pt-BR")
                    self.assertEqual(row["license"], "CC-BY-SA-4.0")
                    self.assertEqual(len(row["tags"]), len(row["tokens"]) + 1)
                    split_targets[row["split"]].add(row["tgt"])

            self.assertGreater(row_count, 30)
            self.assertEqual(split_targets["train"] & split_targets["dev"], set())
            self.assertEqual(split_targets["train"] & split_targets["frozen_test"], set())
            self.assertEqual(split_targets["dev"] & split_targets["frozen_test"], set())


class TestPtBrHuman10kBuilder(unittest.TestCase):
    """Standard 10k PT-BR human benchmark sentence filter and corruptors."""

    def _assert_valid_single_edit(self, original: str, result: tuple[str, list[dict]] | None) -> tuple[str, list[dict]]:
        self.assertIsNotNone(result, f"Expected a corruption for: {original}")
        assert result is not None
        corrupted, edits = result
        self.assertNotEqual(corrupted, original)
        self.assertEqual(len(edits), 1)
        edit = edits[0]
        self.assertIn("wrong", edit)
        self.assertIn("right", edit)
        self.assertNotEqual(edit["wrong"], edit["right"])
        self.assertIn(edit["wrong"], corrupted)
        self.assertIn(edit["right"], original)
        # Replacing the exact corrupted span back with `right` must recover the original sentence.
        recovered = any(
            corrupted[: m.start()] + edit["right"] + corrupted[m.end() :] == original
            for m in re.finditer(re.escape(edit["wrong"]), corrupted)
        )
        self.assertTrue(
            recovered,
            f"Could not recover {original!r} from {corrupted!r} using edit {edit!r}",
        )
        return corrupted, edits

    def test_is_clean_pt_sentence(self) -> None:
        self.assertTrue(bench10k.is_clean_pt_sentence("Nós revisamos todo o relatório técnico ontem à tarde."))
        self.assertTrue(bench10k.is_clean_pt_sentence("Você já terminou de ler aquele livro interessante?"))

        rejected = [
            "Muito curta aqui.",  # < 22 chars
            "A" + " palavra" * 35 + ".",  # > 200 chars / > 32 words
            "Apenas quatro palavras aqui.",  # < 5 words
            "minúscula no início da frase longa.",  # lowercase start
            "Frase longa sem pontuação final válida",  # missing .?!
            "Visite https://example.com para mais detalhes agora.",  # URL
            "Frase com (parênteses) não é aceita aqui.",  # parentheses
            'Frase com "aspas desbalanceadas na ponta.',  # unbalanced quotes
            "Frase com texto em кириллица misturado aqui.",  # non-Latin script
        ]
        for s in rejected:
            with self.subTest(sent=s):
                self.assertFalse(bench10k.is_clean_pt_sentence(s))

    def test_match_case(self) -> None:
        self.assertEqual(bench10k.match_case("casa", "livro"), "livro")
        self.assertEqual(bench10k.match_case("Casa", "livro"), "Livro")
        self.assertEqual(bench10k.match_case("CASA", "livro"), "LIVRO")
        self.assertEqual(bench10k.match_case("A", "à"), "À")
        self.assertEqual(bench10k.match_case("", "livro"), "livro")
        self.assertEqual(bench10k.match_case("Casa", ""), "")

    def test_corrupt_whatsapp_accent(self) -> None:
        rng = random.Random(10)
        samples = [
            "Você não enviou o relatório amanhã.",
            "Por favor, explique o que aconteceu hoje.",
            "A gente vai revisar os documentos agora.",
        ]
        for s in samples:
            with self.subTest(sent=s):
                self._assert_valid_single_edit(s, bench10k.corrupt_whatsapp_accent(s, rng))

    def test_corrupt_crase(self) -> None:
        rng = random.Random(11)
        # 1. Remove legitimate crasis
        s_rem = "Nós chegamos à reunião ontem cedo."
        corrupted, edits = self._assert_valid_single_edit(s_rem, bench10k.corrupt_crase(s_rem, rng))
        self.assertEqual(edits[0], {"wrong": "a", "right": "à"})
        self.assertEqual(corrupted, "Nós chegamos a reunião ontem cedo.")

        # 2. Inject forbidden crasis before infinitive / masculine expression
        s_inj = "O projeto começa a partir de segunda."
        corrupted2, edits2 = self._assert_valid_single_edit(s_inj, bench10k.corrupt_crase(s_inj, rng))
        self.assertEqual(edits2[0], {"wrong": "à", "right": "a"})
        self.assertEqual(corrupted2, "O projeto começa à partir de segunda.")

    def test_corrupt_paronyms(self) -> None:
        rng = random.Random(12)
        samples = [
            "Este sistema ficou muito mais rápido agora.",
            "Moramos nesta cidade há dois anos completos.",
            "O mensageiro sempre traz boas notícias hoje.",
            "Estudamos bastante a fim de passar bem.",
            "Ele acordou de mau humor nesta manhã.",
            "O colega passou mal depois do almoço.",
            "Eles têm muitas tarefas para terminar hoje.",
            "Não sei por que o sistema parou.",
        ]
        for s in samples:
            with self.subTest(sent=s):
                self._assert_valid_single_edit(s, bench10k.corrupt_paronyms(s, rng))

    def test_corrupt_agreement(self) -> None:
        rng = random.Random(13)
        samples = [
            "Nós vamos viajar para o interior amanhã.",
            "Eles foram ao encontro da equipe ontem.",
            "Os alunos entregaram a tarefa no prazo.",
            "Faz dois anos que trabalhamos neste projeto.",
            "Houve muitos problemas durante a atualização ontem.",
        ]
        for s in samples:
            with self.subTest(sent=s):
                self._assert_valid_single_edit(s, bench10k.corrupt_agreement(s, rng))

    def test_corrupt_pronouns_regency(self) -> None:
        rng = random.Random(14)
        samples = [
            "Trouxeram o relatório para eu revisar hoje.",
            "A gente vai terminar a tarefa cedo.",
            "Ela ficou meio cansada depois da viagem.",
            "Com certeza voltaremos ao escritório na segunda.",
            "Não existe segredo entre mim e você.",
        ]
        for s in samples:
            with self.subTest(sent=s):
                self._assert_valid_single_edit(s, bench10k.corrupt_pronouns_regency(s, rng))

    def test_corrupt_spelling_hard(self) -> None:
        rng = random.Random(15)
        samples = [
            "Precisamos analisar esta exceção com calma hoje.",
            "Ter acesso ao privilégio exige muita responsabilidade.",
            "Sempre lembramos de comprar um presente importante.",
        ]
        for s in samples:
            with self.subTest(sent=s):
                self._assert_valid_single_edit(s, bench10k.corrupt_spelling_hard(s, rng))

    def test_corrupt_qwerty_typo(self) -> None:
        rng = random.Random(16)
        sent = "O projeto principal recebeu uma revisão completa ontem."
        known_words = {"projeto", "principal", "recebeu", "revisão", "completa"}
        corrupted, edits = self._assert_valid_single_edit(sent, bench10k.corrupt_qwerty_typo(sent, rng, known_words))
        self.assertNotIn(edits[0]["wrong"], known_words)
        self.assertIn(edits[0]["right"], known_words)
        self.assertNotEqual(corrupted, sent)

    def test_corrupt_multi_error(self) -> None:
        rng = random.Random(17)
        sent = "Nós fomos à reunião para eu analisar o relatório há dois anos com certeza."
        known_words = {"reunião", "analisar", "relatório", "certeza"}
        res = bench10k.corrupt_multi_error(sent, rng, known_words)
        self.assertIsNotNone(res)
        assert res is not None
        corrupted, edits = res
        self.assertNotEqual(corrupted, sent)
        self.assertGreaterEqual(len(edits), 2)
        seen_rights: set[str] = set()
        for edit in edits:
            self.assertNotEqual(edit["wrong"], edit["right"])
            self.assertIn(edit["wrong"], corrupted)
            self.assertNotIn(edit["right"].lower(), seen_rights)
            seen_rights.add(edit["right"].lower())


class TestTrainGectorOnnx(unittest.TestCase):
    """Fail-fast WordPiece encoder guard, ERRANT edit-span F0.5 scoring, and multi-pass evaluation."""

    def test_validate_wordpiece_encoder_accepts_supported_and_rejects_non_wordpiece(self) -> None:
        accepted = [
            "neuralmind/bert-base-portuguese-cased",
            "neuralmind/bert-large-portuguese-cased",
            "distilbert-base-cased",
            "distilbert-base-multilingual-cased",
            "google/electra-base-discriminator",
        ]
        for enc in accepted:
            with self.subTest(accepted_encoder=enc):
                trainer.validate_wordpiece_encoder(enc)
                self.assertIn(enc, trainer.WORDPIECE_ENCODERS)
                self.assertIn(enc, trainer.PERMISSIVE_ENCODERS)

        rejected = [
            "microsoft/mdeberta-v3-base",
            "xlm-roberta-base",
            "microsoft/deberta-v3-small",
            "roberta-base",
            "camembert-base",
            "albert-base-v2",
        ]
        for enc in rejected:
            with self.subTest(rejected_encoder=enc):
                self.assertNotIn(enc, trainer.WORDPIECE_ENCODERS)
                with self.assertRaises(ValueError) as ctx:
                    trainer.validate_wordpiece_encoder(enc)
                self.assertIn("WordPiece", str(ctx.exception))

        # CLI main() must fail fast BEFORE reading dataset or importing torch/transformers.
        with self.assertRaises(ValueError):
            trainer.main(["--dataset", "/nonexistent/dataset.jsonl", "--encoder", "microsoft/mdeberta-v3-base"])

    def test_export_wordpiece_vocab_validates_tokenizer_and_exports_vocab(self) -> None:
        class FakeWordPieceTokenizer:
            name_or_path = "neuralmind/bert-base-portuguese-cased"
            cls_token_id = 2
            sep_token_id = 3
            unk_token_id = 1
            pad_token_id = 0
            do_lower_case = False

            def get_vocab(self) -> dict[str, int]:
                return {"[PAD]": 0, "[UNK]": 1, "[CLS]": 2, "[SEP]": 3, "casa": 4, "##s": 5}

        class FakeSentencePieceTokenizer:
            name_or_path = "microsoft/mdeberta-v3-base"

            def get_vocab(self) -> dict[str, int]:
                return {"<pad>": 0, "<unk>": 1, "<s>": 2, "</s>": 3, "\u2581casa": 4}

        class FakeBpeTokenizer:
            name_or_path = "custom-local-model"

            def get_vocab(self) -> dict[str, int]:
                return {"<s>": 0, "<pad>": 1, "</s>": 2, "<unk>": 3, "\u0120hello": 4}

        with tempfile.TemporaryDirectory() as tmpdir:
            dest = Path(tmpdir) / "vocab.txt"
            meta = trainer.export_wordpiece_vocab(FakeWordPieceTokenizer(), dest)
            self.assertEqual(meta["cls_id"], 2)
            self.assertEqual(meta["sep_id"], 3)
            self.assertEqual(meta["unk_id"], 1)
            self.assertEqual(dest.read_text(encoding="utf-8").splitlines(), ["[PAD]", "[UNK]", "[CLS]", "[SEP]", "casa", "##s"])

            bad_dest = Path(tmpdir) / "bad_vocab.txt"
            with self.assertRaises(ValueError):
                trainer.export_wordpiece_vocab(FakeSentencePieceTokenizer(), bad_dest)
            self.assertFalse(bad_dest.exists())

            with self.assertRaises(ValueError):
                trainer.export_wordpiece_vocab(FakeBpeTokenizer(), bad_dest)
            self.assertFalse(bad_dest.exists())

    def test_extract_token_edits_and_score_edit_spans(self) -> None:
        # 1. Single replace: exact match vs wrong replacement
        src = ["Nós", "vai", "revisar", "hoje", "."]
        tgt = ["Nós", "vamos", "revisar", "hoje", "."]
        self.assertEqual(trainer.extract_token_edits(src, tgt), {(1, 2, "vamos")})
        self.assertEqual(trainer.score_edit_spans(src, tgt, tgt), (1, 0, 0))
        self.assertEqual(trainer.score_edit_spans(src, ["Nós", "fomos", "revisar", "hoje", "."], tgt), (0, 1, 1))

        # 2. Multi-edit (non-adjacent): all matched, partial, and extra spurious edit
        src_m = ["Eu", "foi", "ontem", "a", "reunião", "."]
        tgt_m = ["Eu", "fui", "ontem", "à", "reunião", "."]
        self.assertEqual(trainer.extract_token_edits(src_m, tgt_m), {(1, 2, "fui"), (3, 4, "à")})
        self.assertEqual(trainer.score_edit_spans(src_m, tgt_m, tgt_m), (2, 0, 0))
        self.assertEqual(trainer.score_edit_spans(src_m, ["Eu", "fui", "ontem", "a", "reunião", "."], tgt_m), (1, 0, 1))
        self.assertEqual(trainer.score_edit_spans(src_m, ["Eu", "fui", "ontem", "à", "reunião", "!"], tgt_m), (2, 1, 0))
        # Bridging a middle token merges contiguous ops into a single span `(1, 4, "fui hoje à")`.
        self.assertEqual(trainer.score_edit_spans(src_m, ["Eu", "fui", "hoje", "à", "reunião", "."], tgt_m), (0, 1, 2))

        # 3. Clean sentence: 0 FP when untouched, 1 FP when over-edited
        clean = ["O", "relatório", "está", "pronto", "."]
        self.assertEqual(trainer.extract_token_edits(clean, clean), set())
        self.assertEqual(trainer.score_edit_spans(clean, clean, clean), (0, 0, 0))
        self.assertEqual(trainer.score_edit_spans(clean, ["O", "relatório", "estava", "pronto", "."], clean), (0, 1, 0))

        # 4. Delete
        src_d = ["O", "o", "relatório", "."]
        tgt_d = ["O", "relatório", "."]
        self.assertEqual(trainer.extract_token_edits(src_d, tgt_d), {(1, 2, "")})
        self.assertEqual(trainer.score_edit_spans(src_d, tgt_d, tgt_d), (1, 0, 0))

        # 5. Insert (leading + mid-sentence)
        src_i = ["relatório", "pronto", "."]
        tgt_i = ["O", "relatório", "está", "pronto", "."]
        self.assertEqual(trainer.extract_token_edits(src_i, tgt_i), {(0, 0, "O"), (1, 1, "está")})
        self.assertEqual(trainer.score_edit_spans(src_i, tgt_i, tgt_i), (2, 0, 0))

        # 6. F0.5 calculation
        p, r, f05 = trainer.compute_f05(tp=2, fp=0, fn=2)
        self.assertAlmostEqual(p, 1.0, places=6)
        self.assertAlmostEqual(r, 0.5, places=6)
        self.assertAlmostEqual(f05, (1.25 * 1.0 * 0.5) / (0.25 * 1.0 + 0.5), places=6)

        p2, r2, f05_2 = trainer.compute_f05(tp=2, fp=1, fn=1)
        self.assertAlmostEqual(p2, 2.0 / 3.0, places=6)
        self.assertAlmostEqual(r2, 2.0 / 3.0, places=6)
        self.assertAlmostEqual(f05_2, 2.0 / 3.0, places=6)

        p_over, _, f05_over = trainer.compute_f05(tp=0, fp=1, fn=0)
        self.assertEqual(p_over, 0.0)
        self.assertEqual(f05_over, 0.0)

    def test_apply_edit_tags_to_tokens_matches_rust_transforms(self) -> None:
        self.assertEqual(
            trainer.apply_edit_tags_to_tokens(
                ["o", "relatório", "coração", "a", "falar", "walk"],
                [
                    "$APPEND_Sim",
                    "$DELETE",
                    "$TRANSFORM_SUFFIX_ADD_S",
                    "$TRANSFORM_PT_PLURAL_AO",
                    "$TRANSFORM_PT_ADD_CRASIS",
                    "$REPLACE_revisar",
                    "$TRANSFORM_SUFFIX_ADD_ED",
                ],
            ),
            ["Sim", "relatórios", "corações", "à", "revisar", "walked"],
        )

    def test_calibration_optimizes_edit_span_f05_and_reports_token_metrics(self) -> None:
        id_to_tag = {0: "$KEEP", 1: "$REPLACE_vamos", 2: "$REPLACE_errado"}
        # Row 1: genuine error with strong confidence (p_keep=0.05, p_alt=0.92, sent_err=0.95)
        src1 = ["Nós", "vai", "hoje", "."]
        tgt1 = ["Nós", "vamos", "hoje", "."]
        row1 = trainer._CachedRowPred(
            src_tokens=src1,
            tgt_tokens=tgt1,
            ref_edits=frozenset(trainer.extract_token_edits(src1, tgt1)),
            word_entries=[
                (0, 0, 0.99, 1, 0.01),
                (1, 0, 0.99, 1, 0.01),
                (2, 1, 0.05, 1, 0.92),
                (3, 0, 0.99, 1, 0.01),
                (4, 0, 0.99, 1, 0.01),
            ],
            sent_err=0.95,
        )
        # Row 2: clean sentence with noisy lower-confidence false positive (p_keep=0.35, p_alt=0.62, sent_err=0.65)
        src2 = ["O", "livro", "está", "novo", "."]
        row2 = trainer._CachedRowPred(
            src_tokens=src2,
            tgt_tokens=src2,
            ref_edits=frozenset(),
            word_entries=[
                (0, 0, 0.98, 2, 0.01),
                (1, 0, 0.98, 2, 0.01),
                (2, 0, 0.35, 2, 0.62),
                (3, 0, 0.98, 2, 0.01),
                (4, 0, 0.98, 2, 0.01),
                (5, 0, 0.98, 2, 0.01),
            ],
            sent_err=0.65,
        )
        best = trainer._select_best_calibration([row1, row2], id_to_tag)
        # Optimal threshold suppresses the noisy FP on clean row2 while keeping true edit on row1 -> F0.5 = 1.0
        self.assertEqual(best["edit_tp"], 1)
        self.assertEqual(best["edit_fp"], 0)
        self.assertEqual(best["edit_fn"], 0)
        self.assertEqual(best["precision"], 1.0)
        self.assertEqual(best["recall"], 1.0)
        self.assertEqual(best["f05"], 1.0)
        self.assertEqual(best["token_precision"], 1.0)
        self.assertEqual(best["token_recall"], 1.0)
        self.assertEqual(best["token_f05"], 1.0)

    def test_calibration_prefers_edit_span_f05_over_token_f05_on_partial_contiguous_span(self) -> None:
        id_to_tag = {0: "$KEEP", 1: "$REPLACE_vamos", 2: "$REPLACE_Os", 3: "$REPLACE_livros"}
        # Row A: clean single-token fix (fires at all thresholds up to mep=0.91)
        src_a = ["Nós", "vai", "."]
        tgt_a = ["Nós", "vamos", "."]
        row_a = trainer._CachedRowPred(
            src_tokens=src_a,
            tgt_tokens=tgt_a,
            ref_edits=frozenset(trainer.extract_token_edits(src_a, tgt_a)),
            word_entries=[(0, 0, 0.99, 1, 0.01), (1, 0, 0.99, 1, 0.01), (2, 1, 0.02, 1, 0.95), (3, 0, 0.99, 1, 0.01)],
            sent_err=0.95,
        )
        # Row B: contiguous 2-token span (`O livro` -> `Os livros`) where model only predicts `Os`.
        # Firing Row B improves token_f05 (0.9091 vs 0.7143) but hurts edit-span F0.5 (0.5000 vs 0.8333).
        src_b = ["O", "livro", "novo", "."]
        tgt_b = ["Os", "livros", "novo", "."]
        row_b = trainer._CachedRowPred(
            src_tokens=src_b,
            tgt_tokens=tgt_b,
            ref_edits=frozenset(trainer.extract_token_edits(src_b, tgt_b)),
            word_entries=[
                (0, 0, 0.99, 2, 0.01),
                (1, 2, 0.15, 2, 0.75),
                (2, 3, 0.90, 3, 0.05),
                (3, 0, 0.99, 2, 0.01),
                (4, 0, 0.99, 2, 0.01),
            ],
            sent_err=0.68,
        )
        best = trainer._select_best_calibration([row_a, row_b], id_to_tag)
        # Must gate out Row B to maximize edit-span F0.5 (5/6 = 0.8333) rather than token F0.5 (0.9091).
        self.assertEqual(best["edit_tp"], 1)
        self.assertEqual(best["edit_fp"], 0)
        self.assertEqual(best["edit_fn"], 1)
        self.assertAlmostEqual(best["f05"], round(5.0 / 6.0, 4), places=4)
        self.assertLess(best["token_f05"], 0.80)

    def test_iterative_multipass_evaluation_converges_and_caps_iterations(self) -> None:
        # 2-pass split: `apartir` -> pass 1 `a` -> pass 2 `a partir`
        tag_to_id = {"$KEEP": 0, "$REPLACE_a": 1, "$APPEND_partir": 2}
        row = trainer.SampleRow(
            sample_id="pt-mp-1",
            lang="pt-BR",
            split="dev",
            src="Começamos apartir de amanhã.",
            tgt="Começamos a partir de amanhã.",
            tokens=["Começamos", "apartir", "de", "amanhã", "."],
            tags=["$KEEP", "$KEEP", "$REPLACE_a", "$KEEP", "$KEEP", "$KEEP"],
            error_kinds=["spacing"],
        )

        def fake_predict(cur_tokens: list[str]) -> tuple[list[tuple[int, float, int, float]], float]:
            if cur_tokens == ["Começamos", "apartir", "de", "amanhã", "."]:
                return [(2, 0.05, 1, 0.95)], 0.95
            if cur_tokens == ["Começamos", "a", "de", "amanhã", "."]:
                return [(2, 0.05, 2, 0.95)], 0.95
            return [(0, 0.99, 1, 0.01)], 0.05

        # Single-pass cannot finish 1->2 split (`a` != `a partir`) against true `row.tgt`
        res_1 = trainer._evaluate_iterative_predictor(
            fake_predict, [row], tag_to_id, keep_bias=0.25, min_error_prob=0.5, max_iterations=1
        )
        self.assertEqual(res_1["max_iterations"], 1)
        self.assertEqual(res_1["edit_tp"], 0)
        self.assertEqual(res_1["edit_fp"], 1)
        self.assertEqual(res_1["edit_fn"], 1)
        self.assertEqual(res_1["f05"], 0.0)
        self.assertEqual(res_1["token_f05"], 1.0)

        # Multi-pass (default 2) converges to full `row.tgt` (`a partir`)
        res_2 = trainer._evaluate_iterative_predictor(
            fake_predict, [row], tag_to_id, keep_bias=0.25, min_error_prob=0.5, max_iterations=2
        )
        self.assertEqual(res_2["max_iterations"], 2)
        self.assertEqual(res_2["edit_tp"], 1)
        self.assertEqual(res_2["edit_fp"], 0)
        self.assertEqual(res_2["edit_fn"], 0)
        self.assertEqual(res_2["f05"], 1.0)
        self.assertEqual(res_2["token_f05"], 1.0)

        # Capping check: 99 -> 4, 0 -> 1
        res_cap_hi = trainer._evaluate_iterative_predictor(
            fake_predict, [row], tag_to_id, keep_bias=0.25, min_error_prob=0.5, max_iterations=99
        )
        self.assertEqual(res_cap_hi["max_iterations"], 4)
        res_cap_lo = trainer._evaluate_iterative_predictor(
            fake_predict, [row], tag_to_id, keep_bias=0.25, min_error_prob=0.5, max_iterations=0
        )
        self.assertEqual(res_cap_lo["max_iterations"], 1)


if __name__ == "__main__":
    unittest.main()
