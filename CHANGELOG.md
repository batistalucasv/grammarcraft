# Changelog

All notable changes to GrammarCraft are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Standard GitHub issue templates (`bug_report.md`, `feature_request.md`, `model_provenance.md`), pull request template (`PULL_REQUEST_TEMPLATE.md`), and `CHANGELOG.md`.
- `doc.new` command; `doc.get` reports the bound `path` and whether the document is `dirty`.
- The desktop asks to save, discard or cancel before closing, or before replacing a document with unsaved changes, and shows the file name and unsaved state.

### Changed
- `doc.save` without `path` writes the document's own file. `doc.open` starts a new undo history.
- On the desktop control socket, `doc.new` and `doc.open` refuse to replace unsaved changes without `"discard": true`.

### Fixed
- Undo after opening a file can no longer lead Save to write another document over it.
- Deleting all text and saving now writes an empty document.
- The built-in offline AI Rewrite and Adjust Tone keep line breaks and spacing, never add `[Refined: ...]` to the text, and report that there is nothing to change instead of staging a proposal (#324).
- Save and dictionary export no longer report success for a file that cannot be opened again. `.json` documents and `CUSTOM.DIC` files are now read up to 16 MiB; a larger payload is refused and the existing file is left untouched. A dictionary term that grows past 256 bytes when lowercased is refused when added.

## [0.1.0] - 2026-12-02

### Added
- **Clean-Room Layered Rust Workspace (M0–M1):**
  - `grammarcraft-core` (L0, `wasm32`-clean, zero I/O, panic-free): `Document`, UTF-8-safe `TextSpan`, `WritingGoals`, `LiveTranslationConfig`, `TranslationResult`, `Issue`/`AnalysisReport`, `ReadabilityMetrics`, `WritingScore`, `ToneProfile`, `PersonalDictionary` (`CUSTOM.DIC` UTF-16LE & UTF-8), `IgnoredIssueSet`, `StyleGuide`, `SnippetCatalog`, `SimilarityReport`, 12 `CitationStyle`s + BibTeX, and `AiProposal` word diffs.
  - `grammarcraft-engine` (L2): command-driven `Session` with **57** registered `CommandSpec`s, bounded undo/redo (`MAX_UNDO_STEPS = 200`), `AutomationRoots` filesystem confinement, atomic persistence (`.grammarcraft.json`, rich `.docx` via `craft-docx` + `craft-wordmodel`, `.txt`, `.md`), consent-gated hybrid AI (`craft-ai-native` + SHA-256-verified `ModelRunner`), `LocalOfflineTranslator`, zero-`unsafe` `OsTextBridge`, `WordCraftControlBridge`, and `GlobalHotkeyListener`.
  - Executable CI gates in `xtask` (`ci`, `layers`, `assets`), SPDX license allowlist (`deny.toml`), and clean-room provenance records (`clean-room/`, `docs/licenses-and-sources.md`).
- **Deterministic Proofing, Everyday PT-BR & Rewrite Pipeline (M2, M8):**
  - EN/PT-BR/ES contextual confusables, deep grammar (`grammar_deep.rs`), regional variants, inclusive/formality checks, `upstream_ready` punctuation/spacing checks, linear-time `regex` `StyleGuide` evaluator, 4-axis goal modulation, and local N-gram/Jaccard similarity.
  - Everyday PT-BR accentuation, agreement, and regency rules (`pt_br_everyday.rs`), clean-room two-tier PT-BR SymSpell lexicon (`pt_br_lexicon.rs`), UTF-8-safe reverse byte-offset case folding (`case_fold.rs`), and proper-noun false-positive suppression (`proof_adapter.rs`).
  - Sentence-level deterministic rewrites (`rewrite.rs`, `review.rewrite`) and decoupled off-hot-path Clarity & Tone analysis (`clarity_tone.rs`, `review.clarity_tone`).
  - Priority fusion (`Spelling > Rule > Model`), FNV-1a sentence/paragraph caching, and `analyze_fast` hot-path execution.
- **Local GECToR & ONNX Specialist Pipeline (M8):**
  - Clean-room GECToR edit-tag aligner (`edit_tags.rs`), leak-free synthetic `Train`/`Dev`/`FrozenTest` generator (`synthetic.rs`), calibrated local tagger (`gector_model.rs`), and symmetric INT8 sparse quantization (`QuantizedGectorTagger`, v2 artifact).
  - Pure-Rust `rten` ONNX runtime (`gector_onnx.rs`), `GectorOnnxSpecialist` with sentence chunking, up-to-2-pass original-span composition, optional `verify_edits` gating, and bounded sentence caching, plus shared L2 auto-discovery (`auto_discover_onnx_bundle` / `Session::load_configured_onnx_specialists`) across desktop, CLI, daemon, and native messaging.
  - Frozen 10,000-sentence PT-BR human writing benchmark (`benchmarks/pt_br_human_10k.jsonl.gz`, `pt-br-10k-v1`, hold-out Tatoeba `CC-BY-2.0`) reaching `F0.5 = 0.9432` with `PT-BR v4-distill` + Rules + SymSpell.
- **Native Desktop App, CLI, Persistent Daemon & Browser Extension (M3–M7):**
  - Native `egui` desktop app (`apps/grammarcraft`) with full editor, floating `--quick-review`, anchored `--overlay`, `Live Translate` (`Off | EN | PT-BR | ES`), 6-tab Review Pane, `craft::ui` design-system compliance, AccessKit accessibility, and authenticated loopback `--control`.
  - Thin `grammarcraft-cli` with `commands`, `run`, `check` (`text|json|sarif`), `quick-review`, `clarity-tone`, `translate`, `dataset`, `model`, `hotkey-overlay`, root-confined `mcp`, expanded `native-messaging` host, and persistent `api` daemon (`--stdio` / `--listen` with `GET /v1/health`, `POST /v1/{check,clarity-tone,rewrite,dict/add}`, `v1.rewrite`, bounded 32-client HTTP concurrency with `503` backpressure, and persistent XDG `CUSTOM.DIC` via `--dict-file` / `--no-persist-dict`).
  - Browser extension (`apps/grammarcraft-browser-extension`) with Firefox Manifest V2 (and Chromium Manifest V3 manifest available), isolated Shadow DOM overlay, idle-only proofing, Google Docs adapter, and Local Daemon (`127.0.0.1`) + offline WASM fallback.
  - Cross-platform packaging (`packaging/linux`, `packaging/macos`, `packaging/windows`), including user-scoped `systemd --user` daemon installer (`packaging/linux/install-daemon.sh`), OS context-menu hooks, and GitHub Actions release workflows.
