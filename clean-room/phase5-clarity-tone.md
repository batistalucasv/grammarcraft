# Fase 5 — Módulo Separado e Opcional de Clareza e Tom (Clean-Room)

Este documento registra o desacoplamento arquitetural da **Fase 5** do GrammarCraft: todos os recursos de **clareza**, **legibilidade**, **linguagem inclusiva/formalidade**, **variantes regionais** e **tom** operam em um módulo separado, opcional e assíncrono — **nunca no caminho crítico de correção em tempo real durante a digitação**.

---

## 1. Isolamento do Caminho Crítico de Digitação

| Camada | Caminho Crítico (Digitação em Tempo Real) | Módulo Opcional de Clareza e Tom (Fase 5) |
| --- | --- | --- |
| **L1 (`crates/rules`)** | `AnalysisEngine::analyze_fast` (ortografia, regras determinísticas, GECToR local INT8/FP32, `sentence_cache` + `gector_sentence_cache`) | `ClarityToneAnalyzer::analyze` (`crates/rules/src/clarity_tone.rs`, cache próprio `MAX_CLARITY_TONE_CACHE = 256`, `ClarityToneOptions`) |
| **L2 (`crates/engine`)** | `Session::check_delta_json(..., fast_only=true, ...)` | `Session::analyze_clarity_tone_json` + comando puro `review.clarity_tone` (**56** comandos no total) |
| **API HTTP / NDJSON** | `POST /v1/check` / `v1.check` (`fast_only: true`) | `POST /v1/clarity-tone` / `v1.clarity_tone` (com `latency_ms` e telemetria de cache independente) |
| **CLI** | `grammarcraft-cli check` / `quick-review` | `grammarcraft-cli clarity-tone (--text \| --stdin) [--no-clarity] [--no-tone] [--format json\|text]` |
| **WebExtension / WASM** | `content.js` → `gc_analyze_json` (`fast_only: true`, sempre ativo para ortografia/gramática) | `gc_clarity_tone_json` + opção explícita **desligada por padrão** (`clarityToneOptIn: false`) em `popup.html`/`popup.js`/`background.js` |

### Garantias Verificadas por Testes
1. `AnalysisEngine::analyze_fast` nunca emite alertas `clarity.*`, `style.*`, `tone.*`, `inclusive.*` ou `variant.*` e retorna `ToneProfile::default()`.
2. `ClarityToneAnalyzer::analyze` nunca executa regras de ortografia (`proof.*`) ou modelo neural (`model.*`) e nunca altera ou invalida o cache do caminho crítico (`AnalysisEngine`).
3. Os toggles `ClarityToneOptions` (`include_clarity`, `include_tone`, `include_inclusive_formality`, `include_regional_variants`) permitem habilitar/desabilitar cada dimensão de forma granular (inclusive `ClarityToneOptions::disabled()` com custo zero).

---

## 2. Exemplos de Uso

- **CLI (JSON ou texto):**
  ```bash
  grammarcraft-cli clarity-tone --lang pt-BR --text "Talvez possamos revisar o relatório urgentemente, obrigado!" --format json
  ```
- **API HTTP (`grammarcraft-cli api --listen 127.0.0.1:PORT --token <TOKEN>`):**
  ```http
  POST /v1/clarity-tone HTTP/1.1
  Authorization: Bearer <TOKEN>
  Content-Type: application/json

  {"text":"Maybe the report was written by the team in order to make a decision.","lang":"en-US","include_clarity":true,"include_tone":true}
  ```
- **Via Engine (`Session::run`):** `review.clarity_tone` (também liberado na allowlist do `native-messaging` host).
