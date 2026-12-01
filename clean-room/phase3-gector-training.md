# Fase 3 — Modelo Local GECToR, Calibração de Limiares e Inferência `rten` ONNX (Clean-Room)

Este documento registra a arquitetura, calibração de precisão (`keep_bias` + `min_error_prob`), fusão com prioridade (`Spelling > Rule > Model`) e exportação ONNX da **Fase 3** do GrammarCraft.

---

## 1. Arquitetura de Duas Cabeças & Inferência Iterativa (`crates/rules/src/gector_model.rs`)

Baseada em Omelianchuk et al. (2020), *GECToR – Grammatical Error Correction: Tag, Not Rewrite* (ACL BEA 2020):

1. **Cabeça de Edição (`edit_head`):** produz logits por posição (`$START` + tokens) sobre o vocabulário de edição (`$KEEP`, `$DELETE`, `$APPEND_<tok>`, `$REPLACE_<tok>`, `$TRANSFORM_*`).
2. **Cabeça de Detecção de Erro (`detect_head`):** produz probabilidade `p_error(t) ∈ [0, 1]` por posição; o escore da sentença é `sentence_error_prob = max_t p_error(t)`.
3. **Decodificação Calibrada (`decode_two_head_logits`):**
   - **Porta por sentença:** se `sentence_error_prob < min_error_prob`, toda a sentença recebe `$KEEP` (`gated_by_min_error_prob = true`).
   - **Viés de `KEEP` (`keep_bias`):** soma `keep_bias` à probabilidade pós-softmax de `$KEEP` para priorizar precisão sobre revocação (otimizando **F0,5**).
   - **Limiar por edição (`min_edit_confidence`):** edições individuais abaixo do limiar recuam para `$KEEP`.
4. **Inferência Iterativa:** executa de `1` a `3` passagens (`max_iterations`), encerrando assim que todas as posições retornarem `$KEEP` ou o texto estabilizar.

---

## 2. Treino em 3 Estágios e Calibração Exclusiva no `Dev`

O treino local (`CompactGectorTagger::train_and_calibrate`) e o script PyTorch/Transformer (`training/train_gector_onnx.py`) executam o mesmo protocolo em estágios:

1. **Estágio 1 (`synthetic_pretrain`):** pré-treino em amostras sintéticas corrompidas do split `Train`.
2. **Estágio 2 (`contextual_refinement`):** ajuste fino em amostras multi-erro / contextuais do split `Train`.
3. **Estágio 3 (`precision_finetune`):** ajuste fino final com taxa de aprendizado reduzida incluindo amostras limpas (`$KEEP`) do split `Train`.
4. **Calibração em Grade no `Dev`:** avalia combinações de `(keep_bias, min_error_prob)` **exclusivamente no split `Dev`** (nunca acessa `FrozenTest`), escolhendo a configuração de maior **F0,5** (com desempate por maior precisão e maior `keep_bias`).
5. **Avaliação Isolada no `FrozenTest`:** compara o baseline determinístico da Fase 1 contra o pipeline híbrido da Fase 3 (`Spelling > Rule > Model`) no conjunto congelado (`frozen_manifest_digest`).

---

## 3. Execução Local `rten` ONNX (`crates/engine/src/gector_onnx.rs`) & Encoders Permissivos

- `RtenGectorOnnxRunner` verifica obrigatoriamente o SHA-256 opcional e o limite de tamanho (`MAX_RTEN_MODEL_BYTES = 256 MiB`) antes de chamar `rten::Model::load_file`, executa os tensores `edit_logits` + `detect_probs` em Rust puro e reutiliza exatamente `decode_two_head_logits`.
- O script offline `training/train_gector_onnx.py` aceita somente encoders sob licenças permissivas comerciais:
  - `distilbert-base-multilingual-cased` (`Apache-2.0`)
  - `neuralmind/bert-base-portuguese-cased` (`MIT`)
  - `microsoft/mdeberta-v3-base` (`MIT`)
  - `xlm-roberta-base` (`MIT`)

---

## 4. Resultados Observados (Treino Compacto Local — `seed = 20261201`)

Execução real de `grammarcraft-cli model train --lang all --format json` sobre o dataset clean-room da Fase 2 (`vocab_size = 53`, `feature_count = 1354`, `42` pontos na grade de calibração no `Dev`):

- **Estágios (`Train`):**
  - Estágio 1 (`synthetic_pretrain`, 78 amostras, 6 épocas): `edit_loss = 0.0595`, `detect_loss = 0.1216`
  - Estágio 2 (`contextual_refinement`, 36 amostras, 4 épocas): `edit_loss = 0.0425`, `detect_loss = 0.0911`
  - Estágio 3 (`precision_finetune`, 90 amostras, 4 épocas): `edit_loss = 0.0304`, `detect_loss = 0.0616`
- **Calibração exclusiva no `Dev` (`tuned_on = "dev"`):**
  - Melhor ponto: `keep_bias = 0.15`, `min_error_prob = 0.15`, `min_edit_confidence = 0.45`, `max_iterations = 3`
  - Métrica isolada do modelo no `Dev`: `TP = 4`, `FP = 0`, `FN = 17`, **Precision `1.0000`**, **F0,5 `0.5405`**
- **Avaliação isolada no `FrozenTest` (`49450dcdd2afcc4d`, 33 amostras):**
  - Baseline Fase 1 vs Híbrido Fase 3 (`Spelling > Rule > Model`): `TP = 19`, `FP = 3`, `FN = 13`, **Precision `0.8636`**, **Recall `0.5938`**, **F0,5 `0.7917`** (`0` regressões de falsos positivos ao ativar o modelo local; ganhos adicionais de cobertura escalam ao alimentar corpora externos `CC-BY-SA-4.0`/`CC0-1.0` no treino Transformer `training/train_gector_onnx.py`).

## 5. Comandos Disponíveis

- **Treinar, calibrar no `Dev` e comparar no `FrozenTest`:**
  ```bash
  grammarcraft-cli model train --lang all --out gector-calibrated.json --format json
  ```
- **Rodar inferência iterativa local com calibração customizável:**
  ```bash
  grammarcraft-cli model infer --model gector-calibrated.json --lang pt-BR --text "Voce nao pode revisar o relatorio?"
  ```
- **Via Engine (`Session::run`):** `model.train_calibrate`, `model.infer` e `ai.selectModel`.
