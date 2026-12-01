# Fase 2 — Pipeline de Dados, Geração Sintética de Erros e Extração de Etiquetas (Clean-Room)

Este documento registra a arquitetura, distribuição de ruído sintético, esquema de alinhamento de etiquetas GECToR, protocolo do conjunto congelado (`FrozenTest`), guia de anotação e registro de fontes/licenças para a **Fase 2** do GrammarCraft (`PT-BR` e `EN`).

---

## 1. Fundamentação Pública & Fontes (Clean-Room)

Todas as técnicas da Fase 2 seguem exclusivamente artigos científicos abertos e implementações permissivas, sem cópia de código, regras, listas de erros ou dados de produtos comerciais:

| Técnica / Conceito | Fonte Pública | Licença / Uso | Módulo no GrammarCraft |
|---|---|---|---|
| **Etiquetagem iterativa de edições (`$KEEP`, `$DELETE`, `$APPEND_t`, `$REPLACE_t`, `$TRANSFORM_*`) e `$START`** | Omelianchuk et al. (2020), *GECToR – Grammatical Error Correction: Tag, Not Rewrite* (ACL BEA Workshop 2020, [arXiv:2005.12592](https://arxiv.org/abs/2005.12592)) | Artigo científico aberto (implementação clean-room em Rust) | `crates/rules/src/edit_tags.rs` |
| **Geração sintética de erros por ruído controlado** | Grundkiewicz et al. (2019), *Neural Grammatical Error Correction Systems with Unsupervised Pre-training on Synthetic Data* (NAACL 2019) | Artigo científico aberto (implementação clean-room em Rust) | `crates/rules/src/synthetic.rs` |
| **Extração mínima de spans de edição e métrica F0,5** | Bryant et al. (2017), *Automatic Annotation and Evaluation of Error Types for Grammatical Error Correction* (ERRANT, ACL 2017) | Artigo científico aberto (implementação clean-room em Rust) | `crates/rules/src/edit_tags.rs` (`extract_edit_spans`, `score_edit_pair`, `EditF05Metrics`) |
| **Correção ortográfica por deleção simétrica (SymSpell)** | Wolf Garbe, *SymSpell* (`MIT`, [github.com/wolfgarbe/SymSpell](https://github.com/wolfgarbe/SymSpell)) | `MIT` (implementação clean-room em Rust) | `crates/rules/src/spellcheck.rs` |
| **Corpus semente original PT-BR & EN** | Contribuidores do GrammarCraft | `MIT OR Apache-2.0` | `crates/rules/src/synthetic.rs` (`PT_SEED_TEXTS`, `EN_SEED_TEXTS`) |

---

## 2. Licenças Permitidas & Política de Ingestão Externa

O comando `grammarcraft-cli dataset generate --corpus <PATH> --corpus-lang <pt-BR|en-US> --license <SPDX>` valida obrigatoriamente a licença declarada através de `validate_dataset_license` (`crates/engine/src/dataset.rs`):

- **Permitidas:** `MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `CC0-1.0`, `Unlicense`, `CC-BY-4.0`, `CC-BY-SA-4.0` (ex.: Wikipédia / Wikisource com atribuição preservada nos metadados `license` de cada amostra), `CDLA-Permissive-2.0`.
- **Bloqueadas explicitamente:** qualquer licença não comercial (`*-NC*`, ex.: `CC-BY-NC-4.0`) ou copyleft de código (`GPL*`, `AGPL*`, `LGPL*`).

### Fontes externas recomendadas para expansão em PT-BR e EN (ingestão local fora do repositório git)
- **Wikipédia PT / EN** (`CC-BY-SA-4.0`, uso comercial permitido mantendo atribuição).
- **Textos de domínio público** (`CC0-1.0` / `Unlicense`, ex.: Project Gutenberg após verificação do status público).
- **Corpora acadêmicos GEC verificados** apenas quando a licença permitir uso comercial/redistribuição; corpora com cláusula `-NC` devem ser descartados ou substituídos por anotação própria.

---

## 3. Distribuição Controlada de Ruído Sintético (`synthetic.rs`)

A geração usa PRNG determinístico (`SplitMix64`) com `--seed` configurável e distribuições alvo distintas para refletir os erros mais frequentes de cada idioma:

| Categoria (`SyntheticErrorKind`) | Peso PT-BR | Peso EN | Exemplos de corrupção controlada |
|---|---:|---:|---|
| `diacritic_drop_or_swap` | 22% | 4% | Queda de acentos e crase (`não`→`nao`, `você`→`voce`, `à medida que`→`a medida que`) |
| `homophone_or_confusion` | 18% | 22% | Trocas contextuais (`mas`/`mais`, `onde`/`aonde`, `há`/`a`; `their`/`there`, `your`/`you're`, `affect`/`effect`) |
| `agreement_or_inflection` | 20% | 24% | Concordância e flexão (`faz`/`fazem muitos anos`, `meio`/`meia`, `was`/`were`, `should have`/`should of`, `fewer`/`less`) |
| `typo_or_transposition` | 20% | 24% | Transposição adjacente de caracteres em palavras (`servidor`→`sevrirdor` / meio da palavra) |
| `punctuation_or_spacing` | 12% | 16% | Falta de apóstrofo (`don't`→`dont`), espaço antes de ponto final ou inicial minúscula |
| `word_order_or_omission` | 8% | 10% | Repetição adjacente de palavras (`a a`, `the the`) |

Adicionalmente, o parâmetro `clean_keep_percent` (padrão `10%`) preserva amostras sem ruído (`$KEEP` integral) para calibrar precisão e evitar falsos positivos na Fase 3.

---

## 4. Esquema das Etiquetas e Formato JSONL (`edit_tags.rs` / `dataset.rs`)

Cada amostra gerada em `grammarcraft-cli dataset generate --format jsonl` contém:
- `id`, `lang` (`pt-BR` / `en-US`), `split` (`train` ~70% | `dev` ~15% | `frozen_test` ~15%), `license`
- `src` (frase corrompida), `tgt` (frase limpa de referência), `error_kinds`
- `tokens`: vetor de tokens de `src` (com `$START` implícito na posição `0` de `tags`)
- `tags`: rótulos GECToR do 1º passo (`$KEEP`, `$DELETE`, `$APPEND_<tok>`, `$REPLACE_<tok>`, `$TRANSFORM_CASE_*`, `$TRANSFORM_SUFFIX_*`)
- `passes`: lista completa de passos iterativos (até `MAX_ALIGNMENT_PASSES = 4`)
- `exact_round_trip`: verificação booleana de que `apply_edit_passes(src, passes) == tgt` (0 falhas exigidas)

---

## 5. Conjunto Congelado (`FrozenTest`) e Métrica F0,5

- A divisão `train` / `dev` / `frozen_test` é calculada por hash FNV-1a sobre `(lang, clean_text)`, garantindo **vazamento zero** entre conjuntos mesmo com múltiplas variantes sintéticas por sentença.
- `frozen_manifest_digest` identifica deterministicamente o conjunto `FrozenTest` (`49450dcdd2afcc4d` para os seeds embutidos padrão).
- A avaliação executa `grammarcraft-cli dataset eval-frozen` sobre `FrozenTest` com extração de *edit spans* e cálculo de **Precision**, **Recall** e **F0,5** (onde precisão tem peso 2x sobre revocação).

Baseline determinístico observado na Fase 1 (`seed = 20261201`, `33` amostras no `FrozenTest`, `144` amostras totais, `0` falhas de reconstrução GECToR):

| Escopo | Amostras | TP | FP | FN | Precision | Recall | F0,5 |
|---|---:|---:|---:|---:|---:|---:|---:|
| `en-US` | — | 15 | 2 | 5 | 0.8824 | 0.7500 | 0.8523 |
| `pt-BR` | — | 10 | 1 | 9 | 0.9091 | 0.5263 | 0.7937 |
| **Overall** | **33** | **25** | **3** | **14** | **0.8929** | **0.6410** | **0.8278** |

---

## 6. Guia Mínimo de Anotação Própria (para Dados Reais Futuros)

1. **Edição mínima:** corrija apenas erros objetivos (ortografia, acentuação, pontuação, concordância, regência, homófonos); preserve estilo e vocabulário do autor quando gramaticalmente válidos.
2. **Sentenças limpas:** mantenha cerca de 10–20% de frases sem alteração (`tgt == src`) para avaliar falsos positivos.
3. **Sem dados pessoais (PII):** anonimize nomes reais, e-mails, documentos ou endereços antes de gravar qualquer amostra.
4. **Divisão estrita:** frases anotadas destinadas ao `FrozenTest` nunca entram em calibração de limiares ou pré-treino.
