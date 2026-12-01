# Fase 4 — Otimização (Destilação, Quantização INT8, Cache) e Benchmarks de Latência em CPU (Clean-Room)

Este documento registra a implementação clean-room da **Fase 4** do GrammarCraft: destilação de conhecimento com poda de features, quantização simétrica INT8 esparsa por feature, cache dedicado por sentença para inferência GECToR e verificação de latência em CPU (`p50`/`p95`/`p99`) dentro do orçamento de **`< 300 ms`**.

---

## 1. Técnicas Clean-Room & Fontes Públicas

1. **Destilação de Conhecimento + Poda por Norma L2 (`CompactGectorTagger::distill_student`):**
   - **Referência aberta:** Hinton, Vinyals & Dean (2015), *Distilling the Knowledge in a Neural Network*.
   - **Implementação (`crates/rules/src/gector_model.rs`):** seleciona as `max_features` features de maior energia L2 (`edit_weights` + `detect_weights`) do professor FP32, treina o aluno no split `Train` combinando alvos suaves do professor com temperatura `T = 2.0` (`alpha = 0.5`) e rótulos verdadeiros, e recalibra `(keep_bias, min_error_prob)` exclusivamente no split `Dev` (nunca tocando `FrozenTest`).
2. **Quantização Simétrica INT8 Esparsa (`CompactGectorTagger::quantize_int8` → `QuantizedGectorTagger`):**
   - **Referência aberta:** Jacob et al. (2018), *Quantization and Training of Neural Networks for Efficient Integer-Arithmetic-Only Inference* (CVPR 2018).
   - **Implementação (`crates/rules/src/gector_model.rs` + `crates/engine/src/gector_onnx.rs`):**
     - Escala simétrica por feature (`scale = max_abs / 127.0`, `q = clamp(round(w / scale), -127, 127)`), descartando pesos com `|w| < min_weight_abs` ou `q == 0` (`Vec<(u16, i8)>`).
     - Persistência atômica compacta `QuantizedGectorArtifact` (`schema_version = 2`, `"quantization": "int8_sparse_per_feature"`), carregável de forma unificada junto a artefatos FP32 v1 via `LoadedGectorArtifact::load_any`.
     - Exportação ONNX INT8 offline (`training/train_gector_onnx.py --quantize-int8 --benchmark-onnx`) para modelos Transformer via `onnxruntime.quantization.quantize_dynamic(QuantType.QInt8)`.
3. **Cache Dedicado por Sentença para Inferência GECToR (`crates/rules/src/lib.rs`):**
   - Além do `sentence_cache` completo (`MAX_CACHE_ENTRIES = 4_096`), o `AnalysisEngine` mantém um `gector_sentence_cache` independente indexado por `(sent_text, canonical_tag, model_digest)`.
   - Quando o usuário altera `WritingGoals` (ex.: `Neutral` → `Formal`), `StyleGuide` ou `fast_only`, apenas as regras determinísticas rápidas são recalculadas; a inferência do modelo GECToR reaproveita **100%** dos resultados em cache.
   - `POST /v1/check` (`apps/grammarcraft-cli/src/api.rs`) expõe telemetria sem conteúdo de usuário: `latency_ms`, `cache_hits`, `cache_misses`, `gector_cache_hits`, `gector_cache_misses`, `gector_quantized` e `estimated_memory_bytes`.

---

## 2. Resultados Observados em Release (`--release`, CPU local)

Medições obtidas executando o binário compilado `grammarcraft-cli` em modo `--release` (`seed = 20261201`, dataset clean-room PT-BR + EN da Fase 2):

### 2.1 Compressão, Memória e Preservação de F0,5 (`grammarcraft-cli model quantize --lang all`)

| Métrica | Professor FP32 (Fase 3) | Aluno Destilado + INT8 (Fase 4) | Ganho / Delta |
| --- | ---: | ---: | ---: |
| Features ativas | `1.354` | `640` (`12.223` entradas INT8 não-zero) | `-52,7%` features |
| Artefato serializado (disco) | `1.043.380 B` (~1,00 MiB) | `143.714 B` (~140 KiB) | **7,26x menor (`-86,23%`)** |
| Memória residente estimada (RAM) | `432.867 B` (~423 KiB) | `133.071 B` (~130 KiB) | **`-69,26%` RAM** |
| `Dev` Precision / F0,5 | `1.0000` / `0.5405` | `1.0000` / `0.5405` | **`0.0000` perda** |
| `FrozenTest` (`49450dcdd2afcc4d`, 33 amostras) F0,5 | `0.7917` (`P=0.8636`, `R=0.5938`) | `0.7917` (`P=0.8636`, `R=0.5938`) | **`delta_f05 = 0.0000`** |

### 2.2 Latência em CPU (`grammarcraft-cli model benchmark --lang all --iterations 200 --budget-ms 300`)

Orçamento de produto: **`p95 < 300 ms`** em CPU.

| Cenário (`n = 200` iterações) | Modo INT8 (`p50` / `p95` / `p99` / `max`) | Modo FP32 (`p50` / `p95` / `p99` / `max`) | Status (`< 300 ms`) |
| --- | ---: | ---: | :---: |
| `cold_fast_only` (cache limpo, pior caso) | `1,98 ms` / **`21,21 ms`** / `21,99 ms` / `22,54 ms` | `1,99 ms` / **`21,51 ms`** / `22,02 ms` / `22,15 ms` | **PASS (>14x abaixo)** |
| `warm_sentence_cache` (edição incremental) | `0,0067 ms` / **`0,0097 ms`** / `0,0115 ms` / `0,0153 ms` | `0,0062 ms` / **`0,0087 ms`** / `0,0107 ms` / `0,0130 ms` | **PASS** |
| `goals_change_gector_cache` (troca de metas) | `0,0062 ms` / **`0,0084 ms`** / `0,0158 ms` / `20,18 ms` | `0,0069 ms` / **`0,0109 ms`** / `0,0158 ms` / `20,28 ms` | **PASS (`100%` hit GECToR)** |
| Memória total estimada (`engine + model + caches`) | **`142.310 B`** (~139 KiB) | `442.106 B` (~432 KiB) | **`-67,8%` RAM** |

---

## 3. Comandos Disponíveis

- **Destilar, quantizar para INT8 e salvar artefato compacto v2:**
  ```bash
  grammarcraft-cli model quantize --lang all --max-features 640 --min-weight 0.01 --out gector-int8.json --format json
  ```
- **Rodar benchmark de latência (`p50`/`p95`/`p99`) e memória em CPU:**
  ```bash
  grammarcraft-cli model benchmark --lang all --iterations 200 --budget-ms 300 --format json
  ```
- **Rodar inferência sobre artefato FP32 (v1) ou INT8 (v2):**
  ```bash
  grammarcraft-cli model infer --model gector-int8.json --lang pt-BR --text "Voce nao pode revisar o relatorio?"
  ```
- **Via Engine (`Session::run`):** `model.quantize`, `model.benchmark_latency`, `model.train_calibrate`, `model.infer` (**55** comandos no total).
