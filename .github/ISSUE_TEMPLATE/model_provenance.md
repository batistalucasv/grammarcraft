---
name: Model / Dataset Provenance
about: Clean-room SPDX license and benchmark-isolation verification for a model or dataset
title: "[provenance]: "
labels: ["clean-room", "models"]
assignees: ""
---

## Artifact Identification
- **Artifact type:** (`ONNX Model` / `Pretrained Encoder` / `Training Dataset` / `Lexicon` / `Benchmark`)
- **Name & version / revision:**
- **Upstream source URL:**
- **Declared SPDX license expression:**
- **SHA-256 checksum (if applicable):**

## SPDX License & Clean-Room Checklist
- [ ] License is explicitly commercial-safe and allowlisted (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `CC0-1.0`, `CC-BY-4.0`, `CC-BY-SA-4.0`, or `CC-BY-2.0` for hold-out evaluation).
- [ ] Confirmed **no** copyleft (`GPL`, `LGPL`, `AGPL`), **no** non-commercial (`NC`), **no** no-derivatives (`ND`), and **no** proprietary-product terms or scraped commercial outputs.
- [ ] License file / metadata text archived or referenced in `docs/licenses-and-sources.md` and `clean-room/source-log.md`.
- [ ] No `unsafe` runtime dependencies or disallowed Cargo crates introduced (`deny.toml` remains green).

## Train / Benchmark Isolation Checklist
- [ ] Confirmed **zero overlap / leakage** with the frozen 10,000-sentence PT-BR human writing benchmark (`benchmarks/pt_br_human_10k.jsonl.gz`, SHA-256 `9162eacd9a6f3e90b9901d091218e8a10697c5ce7f44c22150e76194563f5c59`).
- [ ] Deterministic `Train` / `Dev` / `FrozenTest` split documented and reproducible.
- [ ] Model calibration (`keep_bias`, `min_error_prob`) performed strictly on `Dev`, never on frozen test sets.

## Evaluation Summary (if applicable)
- **Benchmark suite:** (e.g. `pt-br-10k-v1`)
- **Precision / Recall / F0.5:**
- **Clean-control FP rate:**
- **Latency (`p50` / `p95`) & artifact size:**
