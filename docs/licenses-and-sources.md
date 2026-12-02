# Registro Consolidado de Licenças e Fontes (Entregável 7 — Clean-Room)

Este documento consolida o registro auditável de **todas as dependências de código, datasets, dicionários, modelos/encoders, referências científicas e assets** utilizados no **GrammarCraft** (`MIT OR Apache-2.0`), incluindo nome, versão, licença SPDX, link público, créditos exigidos e sinalização explícita de compatibilidade comercial.

> **Auditoria verificada em:** `2026-12-01` via `cargo metadata --format-version=1` (`830` pacotes externos resolvidos no grafo do workspace), `deny.toml`, `ATTRIBUTION.md`, `crates/engine/src/dataset.rs`, `crates/engine/src/onnx_manifest.rs` e `training/train_gector_onnx.py`.

---

## 1. Governança & Bloqueios Automatizados de Licenças

O repositório aplica quatro barreiras automatizadas para manter conformidade comercial e clean-room:

1. **Dependências Rust (`deny.toml`):** allowlist SPDX alinhada a `storytold/craft-contrib/standards/licences.md`, bloqueando GPL, LGPL, AGPL e licenças restritivas.
2. **Ingestão de corpora externos (`crates/engine/src/dataset.rs` — `validate_dataset_license`):** aceita apenas `CC0-1.0`, `MIT`, `Apache-2.0`, `CC-BY-4.0`, `CC-BY-SA-4.0` e `MIT OR Apache-2.0`; rejeita automaticamente qualquer licença contendo `-NC`, `GPL`, `LGPL`, `AGPL` ou desconhecida.
3. **Manifesto de modelos ONNX (`crates/engine/src/onnx_manifest.rs` — `validate_permissive_spdx`):** restringe modelos instaláveis a `MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `CC0-1.0`, `Unlicense`, `MIT OR Apache-2.0`, `Apache-2.0 OR MIT` e exige verificação SHA-256 antes do carregamento em `rten`.
4. **Assets não-código (`ATTRIBUTION.md` + `cargo xtask assets`):** falha o CI se qualquer arquivo em `assets/` não tiver autor, fonte e licença registrados.

---

## 2. Dependências Diretas do Workspace Rust (`Cargo.toml` / `Cargo.lock`)

Todas as **22** dependências diretas do workspace são 100% permissivas e compatíveis com uso comercial:

| Dependência | Versão / Revisão | Licença SPDX | Link Público | Uso Comercial |
| --- | --- | --- | --- | --- |
| `craft` | `0.1.0` (`8be80b00`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-libs | Compatível |
| `craft-proof` | `0.1.0` (`8be80b00`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-libs | Compatível |
| `craft-text` | `0.1.0` (`8be80b00`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-libs | Compatível |
| `craft-atomic` | `0.1.0` (`8be80b00`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-libs | Compatível |
| `craft-docx` | `0.1.0` (`8be80b00`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-libs | Compatível |
| `craft-wordmodel` | `0.1.0` (`8be80b00`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-libs | Compatível |
| `craft-ai-core` | `0.1.0` (`a822ad5b`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-ai-integrations | Compatível |
| `craft-ai-openai` | `0.1.0` (`a822ad5b`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-ai-integrations | Compatível |
| `craft-ai-client` | `0.1.0` (`a822ad5b`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-ai-integrations | Compatível |
| `craft-ai-native` | `0.1.0` (`a822ad5b`) | `MIT OR Apache-2.0` | https://github.com/storytold/craft-ai-integrations | Compatível |
| `egui` | `0.37.0` (`932a73b2`) | `MIT OR Apache-2.0` | https://github.com/storytold/egui | Compatível |
| `eframe` | `0.37.0` (`932a73b2`) | `MIT OR Apache-2.0` | https://github.com/storytold/egui | Compatível |
| `egui_kittest` | `0.37.0` (`932a73b2`) | `MIT OR Apache-2.0` | https://github.com/storytold/egui | Compatível (test-only) |
| `winit` | `0.30.13` (`a517b384`) | `Apache-2.0` | https://github.com/storytold/winit | Compatível |
| `thiserror` | `2.0.21` (trans. `1.0.69`) | `MIT OR Apache-2.0` | https://github.com/dtolnay/thiserror | Compatível |
| `regex` | `1.13.2` | `MIT OR Apache-2.0` | https://github.com/rust-lang/regex | Compatível |
| `serde` | `1.0.229` | `MIT OR Apache-2.0` | https://github.com/serde-rs/serde | Compatível |
| `serde_json` | `1.0.154` | `MIT OR Apache-2.0` | https://github.com/serde-rs/json | Compatível |
| `sha2` | `0.10.9` (trans. `0.11.2`) | `MIT OR Apache-2.0` | https://github.com/RustCrypto/hashes | Compatível |
| `ureq` | `3.5.2` | `MIT OR Apache-2.0` | https://github.com/algesten/ureq | Compatível |
| `rten` | `0.28.0` | `MIT OR Apache-2.0` | https://github.com/robertknight/rten | Compatível |
| `rten-tensor` | `0.28.0` | `MIT OR Apache-2.0` | https://github.com/robertknight/rten | Compatível |

---

## 3. Auditoria de Dependências Transitivas (`830` pacotes externos)

Resultado verificado em `cargo metadata --format-version=1`:
- **0 dependências** obrigatórias sob `GPL`, `LGPL`, `AGPL`, `-NC` ou sem licença (`UNSPECIFIED`).
- **Pontos de atenção explicitamente sinalizados:**

| Crate Transitivo | Versão | Expressão SPDX | Link | Observação Comercial / Ação |
| --- | --- | --- | --- | --- |
| `option-ext` (via `dirs-sys`) | `0.2.0` | `MPL-2.0` | https://github.com/soc/option-ext | **Atenção (copyleft fraco por arquivo):** compatível com uso comercial quando usada sem modificações (permitida em `deny.toml` conforme `craft-contrib`). Caso algum dia seja modificada, o arquivo modificado deve manter `MPL-2.0`. |
| `r-efi` | `5.3.0`, `6.0.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | https://github.com/r-efi/r-efi | **Compatível:** licença disjuntiva (`OR`); consumida sob `MIT` / `Apache-2.0` (sem obrigação LGPL). |
| `self_cell` | `1.3.0` | `Apache-2.0 OR GPL-2.0-only` | https://github.com/Voultapher/self_cell | **Compatível:** licença disjuntiva (`OR`); consumida sob `Apache-2.0` (sem obrigação GPL). |
| `bzip2-sys` / `bzip2` | transitivo | `bzip2-1.0.6` | https://sourceware.org/bzip2/ | **Compatível:** licença permissiva estilo BSD; manter aviso de crédito na distribuição binária. |

---

## 4. Datasets, Dicionários e Dados de Treino

### 4.1 Embutidos / Originais do Projeto

| Fonte / Dataset | Versão / Escopo | Licença | Link / Localização | Uso Comercial & Créditos |
| --- | --- | --- | --- | --- |
| Seed corpus PT-BR + EN (`builtin_seed_sentences`) | 48 frases originais + gerador sintético | `MIT OR Apache-2.0` | [`crates/rules/src/synthetic.rs`](../crates/rules/src/synthetic.rs) | **Compatível** — autoria original clean-room. |
| `en-words.dic` (via `craft-proof`) | Dicionário base EN (Moby Hyphenator II, Grady Ward) | Domínio Público (`Public domain`) | https://www.gutenberg.org/ebooks/3204 (`storytold/craft-i18n`) | **Compatível** — crédito mantido em [`ATTRIBUTION.md`](../ATTRIBUTION.md). |
| `en-extra.txt` (via `craft-proof`) | Complemento lexical EN | `MIT OR Apache-2.0` | `storytold/craft-i18n` | **Compatível** — crédito mantido em [`ATTRIBUTION.md`](../ATTRIBUTION.md). |
| Regras declarativas & tabelas contextuais | PT-BR / EN / ES | `MIT OR Apache-2.0` | [`crates/rules/src/`](../crates/rules/src/) | **Compatível** — derivação clean-room própria. |

### 4.2 Datasets Externos Permitidos vs. Bloqueados

| Fonte Externa | Licença SPDX | Link de Referência | Status Comercial |
| --- | --- | --- | --- |
| Textos de domínio público / CC0 (ex.: obras em domínio público) | `CC0-1.0` | https://creativecommons.org/publicdomain/zero/1.0/ | **Permitido** — sem restrição comercial. |
| Tatoeba PT (exportação oficial `por_sentences.tsv.bz2`, 1ª/2ª pessoa cotidiana) | `CC-BY-2.0` | https://downloads.tatoeba.org/exports/per_language/por/por_sentences.tsv.bz2 | **Permitido** — manter atribuição obrigatória (`CC-BY-2.0`). |
| Corpus Carolina (USP/C4AI — **subconjunto filtrado estritamente por documento** em `<sourceDesc>`) | `CC-BY-SA-4.0` / `CC-BY-4.0` / Lei nº 9.610 Art. 8º IV | https://huggingface.co/datasets/carolina-c4ai/corpus-carolina | **Permitido somente após filtro estrito** em `training/pt_br_multisource_collector.py` (`is_permissive_carolina_source_license`), que rejeita 100% dos documentos `-NC`, `-ND`, `GPL` ou sem licença permissiva explícita. |
| Projetos Wikimedia PT / EN (Wikipédia, Wikivoyage, Wikibooks, Wikinews) | `CC-BY-SA-4.0` | https://dumps.wikimedia.org/ | **Permitido com ressalva ShareAlike:** exige atribuição; se redistribuir o *dataset derivado*, aplica-se `CC-BY-SA-4.0`. |
| Documentação & NLU Open-Source PT-BR (`PORTULAN/extraglue`, `vuejs-br/docs-next`, `reactjs/pt-br.react.dev`) | `MIT` / `CC-BY-4.0` | https://huggingface.co/datasets/PORTULAN/extraglue | **Permitido** — manter atribuição `MIT` / `CC-BY-4.0`. |
| Corpora sob `CC-BY-4.0` | `CC-BY-4.0` | https://creativecommons.org/licenses/by/4.0/ | **Permitido** — manter atribuição obrigatória. |
| Corpora não-comerciais (ex.: faixas `CC-BY-NC`, `CC-BY-NC-SA`, datasets acadêmicos restritos sem licença comercial) | `CC-BY-NC-*` / restrita | — | **INCOMPATÍVEL COM USO COMERCIAL — BLOQUEADO** em `validate_dataset_license()`. |
| Dicionários ou regras `GPL` / `LGPL` / `AGPL` (ex.: LanguageTool `LGPL-2.1`, Hunspell PT-BR `LGPL`/`MPL` embutido diretamente sem separação) | `GPL-*` / `LGPL-*` / `AGPL-*` | — | **BLOQUEADO** para embutir/vincular em `deny.toml` e `validate_dataset_license()`. |
| Extração/scraping ou oráculos de produtos comerciais concorrentes | Proprietária | — | **PROIBIDO** pela política clean-room (`clean-room/source-log.md`). |

---

## 5. Modelos Locais, Encoders Permissivos e Stack Offline Python

### 5.1 Modelos Próprios (Runtime Rust / WASM)

| Modelo / Artefato | Versão / Formato | Licença | Localização | Uso Comercial |
| --- | --- | --- | --- | --- |
| `CompactGectorTagger` (FP32, v1) | `schema_version = 1` | `MIT OR Apache-2.0` | [`crates/rules/src/gector_model.rs`](../crates/rules/src/gector_model.rs) | **Compatível** — 100% autoral em Rust puro. |
| `QuantizedGectorTagger` (Destilado + INT8 esparso, v2) | `schema_version = 2` | `MIT OR Apache-2.0` | [`crates/rules/src/gector_model.rs`](../crates/rules/src/gector_model.rs) | **Compatível** — 100% autoral em Rust puro. |

### 5.2 Encoders Transformer Permitidos para Treino Offline (`training/train_gector_onnx.py`)

| Encoder Base | Licença SPDX | Link Público | Uso Comercial |
| --- | --- | --- | --- |
| `distilbert-base-multilingual-cased` | `Apache-2.0` | https://huggingface.co/distilbert/distilbert-base-multilingual-cased | **Compatível** (manter `NOTICE`/licença Apache-2.0) |
| `neuralmind/bert-base-portuguese-cased` (BERTimbau Base, 12 camadas) | `MIT` | https://huggingface.co/neuralmind/bert-base-portuguese-cased | **Compatível** (manter copyright MIT) |
| `neuralmind/bert-large-portuguese-cased` (BERTimbau Large, 24 camadas — Teacher destilação v4) | `MIT` | https://huggingface.co/neuralmind/bert-large-portuguese-cased | **Compatível** (manter copyright MIT) |
| `distilbert-base-cased` (EN especialista, 6 camadas) | `Apache-2.0` | https://huggingface.co/distilbert/distilbert-base-cased | **Compatível** (manter `NOTICE`/licença Apache-2.0) |
| `microsoft/mdeberta-v3-base` | `MIT` | https://huggingface.co/microsoft/mdeberta-v3-base | **Compatível** (manter copyright MIT) |
| `xlm-roberta-base` | `MIT` | https://huggingface.co/FacebookAI/xlm-roberta-base | **Compatível** (manter copyright MIT) |

### 5.3 Dependências Opcionais de Treino Offline (Python — não distribuídas no binário)

| Pacote Python | Licença | Link | Observação |
| --- | --- | --- | --- |
| `torch` (PyTorch) | `BSD-3-Clause` | https://github.com/pytorch/pytorch | Somente treino offline em GPU/CPU |
| `transformers` (Hugging Face) | `Apache-2.0` | https://github.com/huggingface/transformers | Somente treino offline |
| `onnx` | `Apache-2.0` | https://github.com/onnx/onnx | Exportação de grafo ONNX opset 17 |
| `onnxruntime` | `MIT` | https://github.com/microsoft/onnxruntime | Quantização dinâmica INT8 e benchmark opcional |
| `numpy` | `BSD-3-Clause` | https://github.com/numpy/numpy | Benchmark ONNX offline opcional |

---

## 6. Referências Científicas e Algoritmos Públicos (Clean-Room)

Cada técnica de PLN e engenharia de desempenho implementada no projeto baseia-se em literatura científica ou especificação pública aberta:

| Técnica no GrammarCraft | Referência Pública / Artigo Científico | Link Público | Implementação Clean-Room |
| --- | --- | --- | --- |
| Correção ortográfica por distância de edição (Symmetric Delete) | Wolf Garbe, *SymSpell* (MIT) | https://github.com/wolfgarbe/SymSpell | [`crates/rules/src/spellcheck.rs`](../crates/rules/src/spellcheck.rs) |
| Correção gramatical por etiquetagem de edições, duas cabeças, inferência iterativa (1–3 passagens) e calibração (`keep_bias`, `min_error_prob`) | Omelianchuk, Atrasevych, Chernodub & Skurzhanskyi (2020), *GECToR – Grammatical Error Correction: Tag, Not Rewrite* (ACL BEA Workshop 2020) | https://aclanthology.org/2020.bea-1.16/ | [`crates/rules/src/edit_tags.rs`](../crates/rules/src/edit_tags.rs), [`crates/rules/src/gector_model.rs`](../crates/rules/src/gector_model.rs), [`crates/engine/src/gector_onnx.rs`](../crates/engine/src/gector_onnx.rs) |
| Extração de edições por alinhamento e avaliação por **F0,5** | Bryant, Felice & Briscoe (2017), *Automatic Annotation and Evaluation of Error Types for Grammatical Error Correction* (ERRANT, ACL 2017); Dahlmeier & Ng (2012), *Better Evaluation for Grammatical Error Correction* (M² Scorer, NAACL 2012) | https://aclanthology.org/P17-1074/ · https://aclanthology.org/N12-1067/ | [`crates/rules/src/edit_tags.rs`](../crates/rules/src/edit_tags.rs) |
| Destilação de conhecimento (professor → aluno com temperatura `T`) | Hinton, Vinyals & Dean (2015), *Distilling the Knowledge in a Neural Network* | https://arxiv.org/abs/1503.02531 | [`crates/rules/src/gector_model.rs`](../crates/rules/src/gector_model.rs) |
| Quantização simétrica INT8 (`[-127, 127]`) para inferência eficiente em CPU | Jacob et al. (2018), *Quantization and Training of Neural Networks for Efficient Integer-Arithmetic-Only Inference* (CVPR 2018) | https://arxiv.org/abs/1712.05877 | [`crates/rules/src/gector_model.rs`](../crates/rules/src/gector_model.rs) |
| Segmentação Unicode de linhas e grafemas | Unicode Standard Annexes **UAX #14** & **UAX #29** | https://unicode.org/reports/tr14/ · https://unicode.org/reports/tr29/ | [`crates/rules/src/segmentation.rs`](../crates/rules/src/segmentation.rs) (via `craft-text`) |
| Índices de legibilidade abertos (Flesch, Flesch-Kincaid, Gulpease) | Flesch (1948); Kincaid et al. (1975); Lucisano & Piemontese (1988) | Literatura acadêmica pública | [`crates/rules/src/scoring.rs`](../crates/rules/src/scoring.rs) |
| PRNG determinístico (`SplitMix64`) e hash de cache (`FNV-1a`) | Steele, Lea & Flood (2014), *Fast Splittable Pseudorandom Number Generators* (OOPSLA 2014); Fowler–Noll–Vo *FNV-1a* (domínio público) | https://doi.org/10.1145/2660193.2660195 | [`crates/rules/src/synthetic.rs`](../crates/rules/src/synthetic.rs), [`crates/rules/src/lib.rs`](../crates/rules/src/lib.rs), [`crates/rules/src/clarity_tone.rs`](../crates/rules/src/clarity_tone.rs) |

---

## 7. Assets Visuais & Registros Complementares

- Todos os **12** arquivos de ícones em `assets/app-icon/` são obra original dos contribuidores do GrammarCraft sob `MIT OR Apache-2.0`, verificados automaticamente por `cargo xtask assets` contra [`ATTRIBUTION.md`](../ATTRIBUTION.md).
- O histórico cronológico completo de consultas e decisões clean-room permanece registrado em [`clean-room/source-log.md`](../clean-room/source-log.md).
