# GrammarCraft Integration API Surface

GrammarCraft is a **standalone, pure-Rust writing assistant application** that exposes an explicit **API surface** so external applications (such as `WordCraft`, `MailCraft`, ArtCraft's plugin runtime, browsers, and editors) can connect without embedding GrammarCraft's UI or rule internals into their own cores.

## Design Principle

- **Standalone First:** `grammarcraft` owns its domain (`L0`), deterministic rule pipeline (`L1`), command session (`L2`), local/cloud AI & translation state, and standalone desktop UI (`apps/grammarcraft`).
- **Thin Host Adapters:** External apps and ArtCraft plugins act as lightweight clients that send document text/goals/style-guides to GrammarCraft's API surface and render or apply returned `Issue` / `AnalysisReport` / `TranslationResult` payloads.
- **Offline & Consent-Gated by Default:** Deterministic proofing and the offline phrasebook/lexicon lookup (`LocalOfflineTranslator`, `pt`/`en`/`es`; it is not general machine translation and leaves unknown words untranslated) perform zero network I/O. `translate.live` results carry `backend` (`phrasebook`, `identity`, or a cloud label), `coverage` (0.0-1.0 fraction of words translated), `partial`, and `unchanged` so clients can warn about partial output. Any remote AI/translation provider requires explicit user consent via `ai.consent`.

## Current API Transports (Implemented)

| Transport | Entry Point | Framing / Protocol | Primary Consumers |
| --- | --- | --- | --- |
| **In-Process Command Session** | `Session::run(id, params)` (`crates/engine`) | **58** typed `CommandSpec`s + `CmdError` | Desktop UI, CLI, tests, loopback control |
| **CLI One-Shot Proofing** | `grammarcraft-cli quick-review` (`--text`, `--file`, `--stdin`) | JSON (`language`, `stats`, `issues`, `score`, `tone`) or `--apply-all` / `--format sarif` | Scripts, CI, prototype integrations (`batistalucasv/wordcraft`) |
| **CLI One-Shot Translation** | `grammarcraft-cli translate` (`--target`, `--text`, `--stdin`) | JSON or plain text | Scripts, WordCraft fork `Live Translate` |
| **MCP Stdio Server** | `grammarcraft-cli mcp --automation-read-root <dir> --automation-write-root <dir>` | JSON-RPC 2.0 over stdio (root-confined, strict `ALLOWED_COMMANDS`) | AI & automation agents |
| **WebExtension Native Messaging** | `grammarcraft-cli native-messaging` | 4-byte LE `u32` + JSON (`MAX_NATIVE_MESSAGE_BYTES = 1 MiB`, strict `ALLOWED_COMMANDS` incl. `dict.add`, `dict.remove`, `review.rewrite`, `review.clarity_tone`, `style.preset`/`export`/`import`, `ai.selectModel`, `translate.*`) | Browser extension (`apps/grammarcraft-browser-extension`) |
| **WASM Kernel** | `apps/grammarcraft-browser-extension/wasm` (`gc_alloc`, `gc_dealloc`, `gc_analyze_json`, `gc_clarity_tone_json`, `gc_rewrite_json`) | UTF-8 JSON over linear memory (`wasm32-unknown-unknown`) | Offline WebExtension fallback mode |
| **Persistent Plugin & App API** | `grammarcraft-cli api [--stdio \| --listen 127.0.0.1:PORT]` | NDJSON `v1.*` (`v1.health`, `v1.check`, `v1.clarity_tone`, `v1.rewrite`, etc.) + HTTP `GET /v1/health`, `POST /v1/check`, `POST /v1/clarity-tone`, `POST /v1/rewrite`, `POST /v1/dict/add` (`Bearer` / `X-GrammarCraft-Token` auth, 32-client cap with `503` backpressure, XDG `CUSTOM.DIC` persistence) | External apps (`WordCraft`, `MailCraft`, ArtCraft plugins, browser extension daemon mode) |
| **Authenticated Loopback Control** | `grammarcraft --control <port>` | Loopback TCP (`127.0.0.1`) + 4 KiB bounded `control-key.local-*` token | UI/document inspection & automation. Requires both `--automation-read-root <dir>` and `--automation-write-root <dir>` (also when the port comes from the environment); while it is on, the roots limit the whole app, including the user's own Open and Save. Only allow-listed commands run over this socket: `ai.consent`, `ai.installModel`, `overlay.status`, `overlay.capture` and `overlay.apply` are refused and not listed (the user gives AI consent in the app) |

## Persistent Plugin & App API (`grammarcraft-cli api`) — Implemented

One-shot CLI invocations (`quick-review`, `translate`) spawn a fresh process per request. To support low-latency real-time typing and persistent per-document state (`AnalysisEngine` sentence/paragraph cache, local ONNX specialists, `StyleGuide`, `PersonalDictionary`, `translate.live`) across external apps (`WordCraft`, `MailCraft`, browser extensions, and ArtCraft's plugin library):

- **Transports & Concurrency (`grammarcraft-cli api`):**
  - `--stdio`: newline-delimited JSON (NDJSON, `MAX_API_LINE_BYTES = 2 MiB`) over stdin/stdout.
  - `--listen 127.0.0.1:<PORT> --token <TOKEN> | --token-file <PATH>`: loopback-only TCP server accepting both NDJSON and HTTP/1.1 with constant-time `Bearer` / `X-GrammarCraft-Token` authentication and extension-origin CORS allowlisting.
  - **Bounded HTTP Concurrency:** serves up to **`32` concurrent clients** (`MAX_CONCURRENT_HTTP_CLIENTS = 32`) guarded by an RAII connection counter; excess connections receive immediate `503 Service Unavailable` backpressure rather than unbounded thread growth.
  - **Linux User Daemon (`systemd --user`):** [`packaging/linux/install-daemon.sh`](../packaging/linux/install-daemon.sh) installs and manages `grammarcraft-api.service` without root privileges (default `127.0.0.1:47891`, `chmod 600` Bearer token at `~/.config/grammarcraft/api-token`).
- **HTTP Endpoints (`--listen`):**
  - `GET /v1/health`: authenticated liveness and loaded ONNX specialist / cache telemetry check.
  - `POST /v1/check`: fast real-time proofreading with delta offsets (`char_start`/`char_end`), `source`, `latency_ms`, and cache/RAM telemetry.
  - `POST /v1/clarity-tone`: opt-in off-hot-path Clarity & Tone analysis (`ClarityToneAnalyzer`).
  - `POST /v1/rewrite`: sentence-level deterministic rewrite suggestions (`review.rewrite`).
  - `POST /v1/dict/add`: validates and adds a term (`<= 128` chars) to the active `PersonalDictionary` and flushes it to persistent storage when enabled.
- **NDJSON Methods (`api_version: "1"`, `id`, `method`, `params`):**
  - Direct endpoints: `v1.health`, `v1.check`, `v1.clarity_tone`, `v1.rewrite`.
  - Allowlisted `Session::run` commands: `v1.doc.*` (`clear`, `get`, `set_text`), `v1.history.*` (`undo`, `redo`), `v1.goals.set`, `v1.stats.measure`, `v1.review.*` (`apply`, `apply_all`, `check`, `clarity_tone`, `dismiss`, `rewrite`), `v1.dict.add`, `v1.dict.remove`, `v1.style.*` (`add_rule`, `export`, `import`, `list`, `preset`, `remove_rule`), `v1.snippet.*` (`add`, `expand`, `list`, `remove`), `v1.translate.*` (`configure`, `live`, `status`), `v1.ai.selectModel`.
  - Parameters that name a filesystem location (`path`, `file`, `dir`, …) are refused; `v1.style.export` and `v1.style.import` work with inline JSON only.
- **Persistent Personal Dictionary (`CUSTOM.DIC`):**
  - By default, `grammarcraft-cli api` loads and persists `${XDG_DATA_HOME:-~/.local/share}/grammarcraft/CUSTOM.DIC` across restarts whenever `POST /v1/dict/add`, `v1.dict.add`, or `v1.dict.remove` mutates the dictionary.
  - `CUSTOM.DIC` is limited to 16 MiB: a change that would not fit is answered with an error and the file on disk is left as it was.
  - Override the path with `--dict-file <PATH>` or disable disk persistence with `--no-persist-dict` (mutually exclusive).
- **Shared ONNX Specialist Auto-Discovery:**
  - Startup invokes `Session::load_configured_onnx_specialists` (backed by `auto_discover_onnx_bundle`), resolving explicit `--onnx-pt-dir`/`--onnx-en-dir` flags, `GRAMMARCRAFT_ONNX_PT_DIR`/`GRAMMARCRAFT_ONNX_EN_DIR` environment variables, or `${XDG_DATA_HOME:-~/.local/share}/grammarcraft/models/active-{pt-br,en-us}` automatically.
- **WebExtension Native Messaging Allowlist (`grammarcraft-cli native-messaging`):**
  - Exposes `doc.get`, `doc.set_text`, `goals.set`, `review.apply`, `review.apply_all`, `review.check`, `review.clarity_tone`, `review.rewrite`, `review.dismiss`, `dict.add`, `dict.remove`, `style.preset`, `style.export`, `style.import`, `stats.measure`, `ai.selectModel`, `translate.configure`, `translate.live`, and `translate.status` (all filesystem commands and filesystem parameters such as `path` are refused).
- **MCP Allowlist (`grammarcraft-cli mcp`):**
  - `engine_execute` is default-deny, and `engine_commands` lists only what it runs: every registered command except `overlay.status`, `overlay.capture`, `overlay.apply` (OS selection and clipboard), `ai.consent` (AI consent and endpoint) and `ai.installModel` (model download).
  - File commands stay available, confined to the automation read and write roots.
- **ArtCraft Thin Plugin Adapter:**
  - A small, decoupled host plugin consuming `grammarcraft-cli api` so `WordCraft`, `MailCraft`, and future Craft apps can enable GrammarCraft as an external service without adding heavy dependencies or UI code to upstream app cores.

## Documents and unsaved work

- `doc.new {"text"?}` starts a document with no file; `overlay.capture` does too. `doc.open` binds the document to its file and starts a new undo history.
- `doc.get` reports `path` (or `null`) and `dirty`. `doc.save {"path"?}` with a path writes there and binds the document to that file, so later saves go there; without a path it writes the bound file.
- A file over its reader's limit is never written: `.json` 16 MiB, `.docx` 16 MiB, plain text 2 MiB (the text of any document is at most 1 MiB). The save is an error and the existing file is kept.
- `doc.set_text` refuses blank text unless `"allow_empty": true`.
- Only the desktop control socket, whose document belongs to a person, refuses `doc.new` and `doc.open` over unsaved changes unless `"discard": true`.
