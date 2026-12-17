# Training

Offline, clean-room GECToR training pipeline that produces the INT8 ONNX specialist bundles loaded by `GectorOnnxSpecialist` (`crates/engine`). All corpora and base encoders must have permissive licences; provenance is recorded in the bundle's `corpus-provenance.json`.

## Files

| File | Purpose |
| --- | --- |
| `pt_br_multisource_collector.py` | Collects a deduplicated, sentence-segmented PT-BR corpus from permissive sources with a strict licence gate (no `-NC`, `-ND` or GPL) and writes a provenance manifest |
| `synthetic_corpus_builder.py` | Turns clean sentences into synthetic error/correction pairs with GECToR edit tags (PT-BR and EN) |
| `train_gector_onnx.py` | Trains the tagger (optionally teacher-student distillation), calibrates on Dev, exports INT8 ONNX and the WordPiece `vocab.txt` plus `gector_meta.json` bundle |
| `GrammarCraft_GECToR_PT_BR_v5_Distill_L4_Colab.ipynb` | **Canonical PT-BR notebook.** Collect, synthesize, train a 24-layer teacher, distil `v5-distill` (12L) and `v5-fast-6l`, export bundles; sized for a Colab L4 |
| `GrammarCraft_GECToR_PT_EN_Colab.ipynb` | Earlier compact 6-layer PT-BR and EN-US specialist notebook (smaller GPUs, e.g. T4) |
| `tests/test_training_pipeline.py` | stdlib `unittest` suite, run by `cargo xtask python` |

The former v4 distillation notebook was removed: v5 is a superset of it (larger corpus, Top-64 KL, a 6-layer fast student and the leak guard below).

## Benchmark leak guard

The frozen benchmark `benchmarks/pt_br_human_10k.jsonl.gz` (`pt-br-10k-v1`) must never appear in training data, or reported F0.5 is meaningless. The collector takes `--exclude-jsonl <file.jsonl[.gz]>` (repeatable) and drops every sentence that appears in those files. The v5 notebook passes `--exclude-jsonl benchmarks/pt_br_human_10k.jsonl.gz`. Always pass it when building a corpus for a model you intend to benchmark.

## Checks

`cargo xtask python` compile-checks these scripts and runs `training/tests`.
