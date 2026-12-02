# GrammarCraft

A clean-room, pure-Rust **standalone writing assistant** with an explicit **integration API surface** ([`docs/api-surface.md`](docs/api-surface.md)) so external apps (`WordCraft`, `MailCraft`, ArtCraft's plugin runtime, browsers, and editors) can connect without embedding GrammarCraft internals. Built on the Craft template: a panic-free domain crate (`grammarcraft-core`, `wasm32`-ready), a deterministic incremental proofing, everyday PT-BR + SymSpell lexicon, contextual (EN/PT-BR/ES), variant, deep-grammar, sentence-rewrite, clarity/tone, inclusive/formality, upstream-ready punctuation/typography, style-guide, and local similarity crate (`grammarcraft-rules`, `wasm32`-ready), a command-driven session engine (`grammarcraft-engine`) with `57` commands, `.docx`/`.grammarcraft.json`/`.txt`/`.md` persistence, shared local ONNX GECToR specialist discovery (`rten`), `craft-ai-native` storage, consent-gated `translate.live`, a zero-`unsafe` multi-OS `OsTextBridge` (`os_bridge.rs`), and a pure-Rust `WordCraftControlBridge` loopback `--control` adapter (`wordcraft_bridge.rs`), a native desktop UI (`apps/grammarcraft`) with floating `--quick-review` and anchored `--overlay` modes plus `Live Translate` selector (`Off | EN | PT-BR | ES`), a thin CLI with persistent `api` daemon, `quick-review`, `translate`, `clarity-tone`, root-confined `mcp`, and WebExtension `native-messaging` (`apps/grammarcraft-cli`), a local-daemon + WASM browser extension (`apps/grammarcraft-browser-extension`), a frozen 10,000-sentence PT-BR human writing benchmark (`benchmarks/`), and automated CI/release/daemon/OS-context-menu packaging (`cargo xtask ci`, `packaging/`, `.github/workflows/{ci,house-rules,release}.yml`).

## Quick start

```bash
cargo xtask ci
cargo run -p grammarcraft
cargo run -p grammarcraft -- --quick-review --text "Their going to the office."
cargo run -p grammarcraft -- --quick-review --file path/to/notes.md
cargo run -p grammarcraft -- --overlay
cargo run -p grammarcraft -- --control 0 --control-token-file /path/to/token --automation-read-root ./docs --automation-write-root ./docs
cargo run -p grammarcraft-cli -- --version
cargo run -p grammarcraft-cli -- commands
cargo run -p grammarcraft-cli -- run doc.set_text '{"text":"Olá, bom dia."}'
cargo run -p grammarcraft-cli -- run translate.live '{"target_lang":"en","apply":true}'
cargo run -p grammarcraft-cli -- check path/to/document.docx --format sarif
cargo run -p grammarcraft-cli -- quick-review --text "Their going to the office." --apply-all
cargo run -p grammarcraft-cli -- quick-review --text "Their going to the office." --format sarif
cargo run -p grammarcraft-cli -- translate --target en --text "Olá, bom dia." --format json
cargo run -p grammarcraft-cli -- mcp --automation-read-root ./docs --automation-write-root ./docs
cargo run -p grammarcraft-cli -- api --stdio
cargo run -p grammarcraft-cli -- api --listen 127.0.0.1:7985 --token local-dev-token
cargo run -p grammarcraft-cli -- native-messaging
cargo run -p grammarcraft-cli -- hotkey-overlay --hotkey Ctrl+Shift+G --once --mock-trigger --mock-text "Their going."
```

Expected:
- `cargo run -p grammarcraft` launches the full native `egui` desktop app (light/dark themes, `craft::ui` controls, redundant category underlines, bidirectional 6-tab Review Pane including `AI Assist` and `Citations & Similarity`, `Live Translate` toolbar selector translating completed sentences on `.`, `!`, `?`, `\n` with immediate `Undo`, native file dialogs, keyboard navigation, and AccessKit support); `--quick-review` opens a compact `460x540` always-on-top window (`--text`, `--file`, `--from-clipboard`, `Apply All`, `Apply All & Copy`, `Paste & Review`, `Copy Text`, `Live Translate`, and `Escape` without focus traps); `--overlay` opens the anchored floating OS Overlay (`AlwaysOnTop`, `ViewportCommand::OuterPosition`, `Capture Selection`, `Replace in App`, combined with `Live Translate`); and `--control` starts an authenticated loopback control server (`craft/automation`).
- `grammarcraft-cli -V` / `--version` prints `grammarcraft-cli <version>`; `commands` lists all **57** registered `CommandSpec` entries (`doc.*`, `history.*`, `goals.set`, `stats.measure`, `review.*` incl. `review.apply_all`/`review.clarity_tone`/`review.rewrite`, `dict.*`, `style.*` incl. `style.preset`/`style.export`/`style.import`, `snippet.*`, `ai.*` incl. `ai.models`/`ai.installModel`, `similarity.check`, `citations.*`, `translate.*`, `overlay.*`, `dataset.*`, `model.*`); `check <file>` and `quick-review` support `--format text|json|sarif` (SARIF 2.1.0).
- `grammarcraft-cli quick-review` accepts `--text <TEXT>`, `--file <PATH>`, or `--stdin` (bounded by `MAX_DOCUMENT_BYTES`), optional `--lang`/`--audience`/`--formality` goals, and outputs compact JSON (`language`, `stats`, `issues`, `score`, `tone`) or corrected text with `--apply-all`.
- `grammarcraft-cli translate` accepts `--target <en|pt-BR|es>`, `--text <TEXT>` or `--stdin` (bounded by `MAX_DOCUMENT_BYTES`), and `--format json|text` wrapping `translate.configure` + `translate.live`.
- `native-messaging` runs a 4-byte little-endian `u32` length-prefixed JSON stdio host (`MAX_NATIVE_MESSAGE_BYTES = 1 MiB`) restricted to a safe command allowlist (`doc.*`, `goals.set`, `review.*` incl. `review.clarity_tone`/`review.rewrite`, `dict.add`/`dict.remove`, `style.preset`/`style.export`/`style.import`, `stats.measure`, `ai.selectModel`, `translate.*`) via `Session::run`.
- `mcp` refuses to start unless both `--automation-read-root <dir>` and `--automation-write-root <dir>` are supplied.

## Layout

| Path | What lives there | Rule it enforces |
|---|---|---|
| `crates/core` | `Document`, `TextSpan`, `WritingGoals` (`inclusive_language`), `LiveTranslationConfig`, `TranslationResult`, `Issue`, `ReadabilityMetrics`, `WritingScore`, `ToneProfile`, `PersonalDictionary` (`CUSTOM.DIC`), `IgnoredIssueSet`, `StyleGuide`, `SnippetCatalog`, `SimilarityReport`, 12 `CitationStyle`s + BibTeX, `AiProposal` + `compute_word_diff`, `CoreError` | L0: no I/O, no `serde_json`, no UI, `wasm32`-clean, bounded input, no panics |
| `crates/rules` | `AnalysisEngine`, sentence/paragraph cache, `case_fold.rs` UTF-8-safe reverse byte-offset mapper, `craft-proof` adapter, `craft-text` (`segment`) UAX #14/#29 segmentation (`segmentation.rs`), `pt_br_everyday.rs` + `pt_br_lexicon.rs` PT-BR SymSpell, `rewrite.rs`, `clarity_tone.rs` (off-hot-path Clarity & Tone), expanded EN/PT-BR/ES contextual, deep grammar (`grammar_deep.rs`), inclusive/formality rules, `upstream_ready` (`check_text`), regional variant checks, linear-time `regex` `StyleGuide` evaluator, local GECToR edit-tagger (`gector_model.rs`), `check_local_similarity`, and clean-room GEC & clarity benchmark (`benchmark.rs`) | L1: pure deterministic analysis (`core`, `craft-proof`, `craft-text`, `regex`), `wasm32`-clean |
| `crates/engine` | `Session`, `CommandSpec` (**57** commands incl. `review.apply_all`, `review.clarity_tone`, `review.rewrite`, `style.preset`/`export`/`import`, `ai.models`/`installModel`, `translate.*`, `overlay.*`, `dataset.*`, `model.*`), `Registry`, `CmdError`, bounded undo/redo, `io` (`craft-atomic`, rich `.docx` formatting via `craft-docx` + `craft-wordmodel` + `docx_sync.rs`), `file_access` (`AutomationRoots`), `gector_onnx.rs` (`GectorOnnxSpecialist` sentence chunking/2-pass/cache, `auto_discover_onnx_bundle` / `Session::load_configured_onnx_specialists`), `ai` (`EngineRegistry`/`ModelRunner` + `RtenTextModelRunner` via `rten` `0.28.0` + `LocalOfflineBackend` + `CraftProviderBackend` + `craft-ai-native`), `onnx_manifest`, `translate`, `os_bridge` + `wordcraft_bridge`, `hotkey` | L2: every action is a command; parameters, paths, weights, and AI consent/secrets are validated once |
| `apps/grammarcraft` | Native `egui`/`eframe` desktop app (`craft` `ui`, `ui-app`, `theme-store`, `dialogs`, `automation`), full editor + floating `--quick-review` + anchored `--overlay` (`Capture Selection` / `Replace in App`), `Live Translate` (`Off \| EN \| PT-BR \| ES`), `craft::ui` controls (`Select`, `Progress`, `Divider`, `Checkbox`, `TextField::lines(5)`), `Style & Snippets` presets & JSON import/export, `design-lint.toml` (`0 findings`, `0 exemptions`) + `clippy.toml`, AccessKit, `--control` loopback server, headless UI/control tests | Front end: all mutations routed through `Session::run` |
| `apps/grammarcraft-cli` | `commands`, `run`, `check` (`--format text\|json\|sarif`), `quick-review`, `clarity-tone`, `translate`, `dataset`, `model`, `stats`, `-V`/`--version`, persistent `api` daemon (`--stdio` / `--listen` with `GET /v1/health`, `POST /v1/{check,clarity-tone,rewrite,dict/add}`, 32-client cap, XDG `CUSTOM.DIC`), JSON-RPC stdio `mcp`, WebExtension `native-messaging` host, `hotkey-overlay` | Front end: stays thin; behaviour lives in `grammarcraft-engine` |
| `apps/grammarcraft-browser-extension` | Firefox Manifest V2 (with Chromium Manifest V3 manifest available), Shadow DOM overlay, idle-only proofing, Google Docs adapter, and Local Daemon (`127.0.0.1`) + WASM fallback (+ optional `nativeMessaging` host configs) | Excluded from workspace Cargo glob; logic stays in Rust (`wasm32` / local daemon / `native-messaging`) |
| `benchmarks/` | Frozen 10,000-sentence PT-BR human writing benchmark (`pt_br_human_10k.jsonl.gz`, `run_ptbr_10k.py`; `F0.5 = 0.9432` with `PT-BR v4-distill`) | Standard leak-free PT-BR evaluation gate (`pt-br-10k-v1`) |
| `xtask` | `ci`, `layers`, `assets` | Quality rules are executable gates |
| `locales/` | `en/grammarcraft.tsv` English string catalog (`context<TAB>English<TAB>English`) | Compatible with `storytold/craft-i18n` |
| `assets/` & `packaging/` | 12 app-icon assets (`assets/app-icon/`), `packaging/env.sh`, `check-icons.sh`, `linux/` (tarball, `.deb`/`.rpm`, `.AppImage`, `.flatpak`, `install-daemon.sh` `systemd --user` installer, Quick Review `.desktop` & `install-quick-review.sh`), `macos/` (`Info.plist.in`, `entitlements.plist`, `package.sh`, `verify.sh`, `import-cert.sh`), `windows/` (WiX v5 `.msi`, portable/symbols `.zip`, `sign.ps1`, `register-context-menu.ps1`) | All 12 icon assets attributed in `ATTRIBUTION.md` and checked by `cargo xtask assets` + `packaging/check-icons.sh` |
| `clean-room/` | `README.md`, `assumptions.md`, `plan.md`, `source-log.md`, `derivation/grammar-clarity-rules.md`, `freeze.md`, `verification.md`, `phase2–5-*.md` | Clean-room provenance, derivation, freeze, and verification records |
| `docs/` | architecture, api-surface, feature-names, target-app-parity, gaps, licenses-and-sources, roadmap, [`CHANGELOG.md`](CHANGELOG.md) | Repository state and engineering plan |
| `deny.toml` | SPDX licence allowlist matching `craft-contrib/standards/licences.md` | Blocks GPL/LGPL/AGPL and unallowed licences |
| `AGENTS.md` | Shared `craft-agents` rules + repository rules | Humans and agents follow the same rules |

## Core rules

1. **Never crash.** `#![deny(clippy::unwrap_used, …)]` in every production crate root, `unsafe_code = "forbid"`, errors returned with `?`, and all external input bounded before allocating.
2. **Everything is a command.** Every user-visible action is a `CommandSpec` dispatched through `Session::run`.
3. **Layers point downward.** `cargo xtask layers` fails on upward, lateral, or unregistered workspace dependencies (`grammarcraft` / `grammarcraft-cli` → `engine` → `rules` → `core`).

## Licence

MIT OR Apache-2.0, at your option. See [`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE), [`NOTICE`](NOTICE), [`ATTRIBUTION.md`](ATTRIBUTION.md), and [`deny.toml`](deny.toml).
