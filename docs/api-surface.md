# GrammarCraft Integration API Surface

GrammarCraft is a **standalone, pure-Rust writing assistant application** that exposes an explicit **API surface** so external applications (such as `WordCraft`, `MailCraft`, ArtCraft's plugin runtime, browsers, and editors) can connect without embedding GrammarCraft's UI or rule internals into their own cores.

## Design Principle

- **Standalone First:** `grammarcraft` owns its domain (`L0`), deterministic rule pipeline (`L1`), command session (`L2`), local/cloud AI & translation state, and standalone desktop UI (`apps/grammarcraft`).
- **Thin Host Adapters:** External apps and ArtCraft plugins act as lightweight clients that send document text/goals/style-guides to GrammarCraft's API surface and render or apply returned `Issue` / `AnalysisReport` / `TranslationResult` payloads.
- **Offline & Consent-Gated by Default:** Deterministic proofing and `LocalOfflineTranslator` (`pt`/`en`/`es`) perform zero network I/O. Any remote AI/translation provider requires explicit user consent via `ai.consent`.

## Current API Transports (Implemented)

| Transport | Entry Point | Framing / Protocol | Primary Consumers |
| --- | --- | --- | --- |
| **In-Process Command Session** | `Session::run(id, params)` (`crates/engine`) | 47 typed `CommandSpec`s + `CmdError` | Desktop UI, CLI, tests, loopback control |
| **CLI One-Shot Proofing** | `grammarcraft-cli quick-review` (`--text`, `--file`, `--stdin`) | JSON (`language`, `stats`, `issues`, `score`, `tone`) or `--apply-all` / `--format sarif` | Scripts, CI, prototype integrations (`batistalucasv/wordcraft`) |
| **CLI One-Shot Translation** | `grammarcraft-cli translate` (`--target`, `--text`, `--stdin`) | JSON or plain text | Scripts, WordCraft fork `Live Translate` |
| **MCP Stdio Server** | `grammarcraft-cli mcp --automation-read-root <dir> --automation-write-root <dir>` | JSON-RPC 2.0 over stdio (root-confined) | AI & automation agents |
| **WebExtension Native Messaging** | `grammarcraft-cli native-messaging` | 4-byte LE `u32` + JSON (`MAX_NATIVE_MESSAGE_BYTES = 1 MiB`, strict `ALLOWED_COMMANDS`) | Browser extension (`apps/grammarcraft-browser-extension`) |
| **WASM Kernel** | `apps/grammarcraft-browser-extension/wasm` (`gc_alloc`, `gc_dealloc`, `gc_analyze_json`) | UTF-8 JSON over linear memory (`wasm32-unknown-unknown`) | Offline WebExtension default mode |
| **Persistent Plugin & App API** | `grammarcraft-cli api [--stdio \| --listen 127.0.0.1:PORT]` | NDJSON `v1.*` (`v1.check`, etc.) + HTTP `POST /v1/check` (`Bearer`/header token auth, delta offsets, `char_start`/`char_end`, `source`, `latency_ms`) | External apps (`WordCraft`, `MailCraft`, ArtCraft plugins, web clients) |

| **Authenticated Loopback Control** | `grammarcraft --control <port>` | Loopback TCP (`127.0.0.1`) + 4 KiB bounded `control-key.local-*` token | UI/document inspection & automation |

## Persistent Plugin & App API (`grammarcraft-cli api`) — Implemented

One-shot CLI invocations (`quick-review`, `translate`) spawn a fresh process per request. To support low-latency real-time typing and persistent per-document state (`AnalysisEngine` paragraph cache, `StyleGuide`, `PersonalDictionary`, `translate.live`) across external apps (`WordCraft`, `MailCraft`, and ArtCraft's plugin library):

- **`grammarcraft-cli api` (stdio NDJSON / authenticated local socket daemon):**
  - Long-lived session server avoiding process-spawn overhead on `0.35s` typing debounces.
  - Versioned request/response envelope (`api_version: "1"`, `id`, `method`, `params`) mapped cleanly onto `Session::run` / `Registry` with bounded payload limits (`MAX_DOCUMENT_BYTES`).
  - Core plugin methods: `v1.health`, `v1.doc.set_text`, `v1.goals.set`, `v1.style.import` / `v1.style.preset`, `v1.review.check`, `v1.review.apply`, `v1.review.apply_all`, `v1.translate.configure`, `v1.translate.live`.
- **ArtCraft Thin Plugin Adapter:**
  - A small, decoupled host plugin consuming `grammarcraft-cli api` so `WordCraft`, `MailCraft`, and future Craft apps can enable GrammarCraft as an external service without adding heavy dependencies or UI code to upstream app cores.
