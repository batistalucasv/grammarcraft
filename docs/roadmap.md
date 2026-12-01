# Roadmap

Status: **M0–M5 complete, M6-3 through M6-11 and WordCraft `--control` bridge (`de7667c` PR #29) + WordCraft Editor Overview (`batistalucasv/wordcraft#204` `f3f91f8`) merged; M6.2 full WordCraft integration (dedicated `Writing` ribbon tab, real-time feedback/tuning, in-app `translate.live`, `storytold/craft-libs#3975`), published production ONNX weight artifacts, `craft-i18n` sync, `craft-ai-agents` registration, RFC-gated browser extension, and Rule 4 portal lookups remain open.**

A milestone is done only when every checkbox is verified in a fresh clone (and on GitHub Actions where noted), never when code is merely drafted.

## M0 — Repository instantiation & clean-room foundation

- [x] Copy `craft-template/template/`, rename `myapp` → `grammarcraft` before first commit (`42f4fb7`), verify `cargo xtask ci` locally, and publish `batistalucasv/grammarcraft` `main`
- [x] Initialize `clean-room/` (`README.md`, `assumptions.md`, `plan.md`, `source-log.md`), `docs/feature-names.md`, `docs/target-app-parity.md`, `docs/gaps.md`, and `docs/roadmap.md`
- [x] Set `rust-version = "1.95"` in root `Cargo.toml` and migrate `AGENTS.md` to the `craft-agents` block (`RFC-0072`)
- [x] Configure `deny.toml` enforcing `craft-contrib/standards/licences.md` allowlist (blocking GPL/LGPL/AGPL and NC datasets; `cargo-deny` binary not installed locally for offline execution)
- [x] Pin single `storytold/egui` (`932a73b28560acb1a695533307b2cd0d66a42081`) and `storytold/winit` (`a517b3846ee8457d84ee4975110bfda6797c44dc`) revisions matching `craft-libs` (`8be80b006888ae023d61eed265241c9b78b84981`) in root `Cargo.toml`
- [ ] Complete interactive USPTO, EUIPO/TMview, and WIPO Class 9/42 portal lookups in `docs/feature-names.md` before public v1.0 release (owner trademark list & 3-unrelated-product descriptive uses verified)
- [x] Confirm `gate.yml@main` and `house-rules.yml@main` pass together on PR with branch protection enabled on `main` (`enforce_admins: true`, requiring `gate / gate (ubuntu-24.04)` and `house-rules / House rules match craft-contrib`)

## M1 — Core domain, persistence, undo/redo & confined CLI/MCP

- [x] Replace `Note` example with `grammarcraft-core` (L0): `Document`, UTF-8-safe `TextSpan`, `WritingGoals`, `LiveTranslationConfig`, `TranslationResult`, `TextStats`, `IssueId`, `IssueCategory`, `Severity`, `Confidence`, `Replacement`, `Issue`, `IssueList`, `ReadabilityMetrics`, `WritingScore`, `ToneProfile`, `PersonalDictionary`, `IgnoredIssueSet`, `CoreError`, and `MAX_*` bounds (zero I/O / zero `serde_json` / zero panics)
- [x] Implement `grammarcraft-rules` (L1) base pipeline wrapping `craft-proof` with per-paragraph incremental caching, per-document ignore/dictionary isolation, initial clarity/style rules, open readability metrics, `WritingScore`, and span-anchored `ToneProfile`
- [x] Implement `grammarcraft-engine` (L2): `Session`, bounded undo/redo stack (`MAX_UNDO_STEPS = 200`), versioned atomic save/open (`.grammarcraft.json` v1, `.docx` via `craft-docx` + `craft-wordmodel`, `.txt`, `.md` via `craft-atomic`), and `AutomationRoots` file confinement (`file_access.rs`)
- [x] Register `CommandSpec` catalog (`doc.*`, `history.*`, `goals.set`, `stats.measure`, `review.*` incl. `review.apply_all`, `dict.*`, `style.*`, `snippet.*`, `ai.*` incl. `ai.models`/`ai.installModel`, `similarity.check`, `citations.*`, `translate.*`, `overlay.*` — 44 commands) with `hostile_parameters_never_panic` passing 100%
- [x] Ship `grammarcraft-cli` (`check`, `quick-review`, `stats`, `run`, `commands`, `-V`/`--version`, `native-messaging`) + `grammarcraft-cli mcp` refusing startup without `--automation-read-root` and `--automation-write-root`
- [x] Integrate `craft-text` (`segment`) UAX #14/#29 line-break and extended-grapheme segmentation (`crates/rules/src/segmentation.rs`) while keeping `grammarcraft-core` + `grammarcraft-rules` `wasm32-unknown-unknown`-clean

## M2 — Deterministic writing & style engine

- [x] Add EN, PT-BR, and ES (`es*`) contextual spelling rules (homophones/paronyms) and regional variant consistency alerts (`en-US`/`en-GB`, `pt-BR`/`pt-PT`)
- [x] Implement `PersonalDictionary` (`case_sensitive` + `CUSTOM.DIC` UTF-16LE BOM and UTF-8), declarative `StyleGuide` (`PreferredTerm`, `BrandCasing`, linear-time `PatternRule` with `regex = "1"`), and `SnippetCatalog` (`{{placeholder}}` expansion) across L0/L1/L2 + `style.*`/`snippet.*`/`dict.*` commands
- [x] Implement initial clarity & style analyzers (EN/PT-BR passive voice modulated by `WritingGoals`, long sentences, common redundancies, sliding-window lexical repetition), open readability indices (Flesch, Flesch-Kincaid, Gulpease, reading/speaking times), and transparent 0–100 `WritingScore`
- [x] Add `Document`-independent `crates/rules/src/upstream_ready.rs` delimiter, straight-quote, bracket-spacing, and comma/semicolon-spacing rules with false-positive guards (EN/PT-BR/ES) and verify `grammarcraft-core` + `grammarcraft-rules` compile cleanly for `wasm32-unknown-unknown`
- [x] Expand deterministic grammar rules (`grammar_deep.rs`: EN comma splices/agreement/`less` vs `fewer`, PT-BR crasis/existential, ES `dequeísmo`/existential) and clarity/nominalization/syntactic-rhythm analyzers (`clarity.nominalization`, `clarity.monotonous_rhythm` / `has_uniform_sentence_rhythm`) without copyleft code or rules
- [x] Create `clean-room/derivation/grammar-clarity-rules.md`, `clean-room/freeze.md`, and `clean-room/verification.md` recording deterministic rules and anti-false-positive verification cases
- [x] Ship `--format text|json|sarif` (SARIF 2.1.0) on `grammarcraft-cli check` and `quick-review` (`apps/grammarcraft-cli/src/output.rs`)
- [x] Add EN/PT-BR/ES `clarity.vague_verb` & `style.weak_modifier` tables, full 4-axis `WritingGoals` (`Audience`, `Formality`, `Context`, `Purpose`) modulation, and 39-case clean-room GEC & clarity precision/recall/F0.5 benchmark suite (`crates/rules/src/benchmark.rs`, recorded in `clean-room/verification.md`)

## M3 — Native `egui` desktop app & accessibility

- [x] Build `apps/grammarcraft` using `craft` (`ui`, `ui-app`, `theme-store`, `dialogs`, `automation`; `craft::ui::shell::app::{AppSpec, run}`) with light/dark themes (`gamma_multiply`), native file dialogs, floating `--quick-review` mode (`460x540`, `AlwaysOnTop`, `--text`, `--file`, `--from-clipboard`, `Apply All`, `Apply All & Copy`, `Paste & Review`, `Copy Text`, `Escape`), anchored `--overlay` mode (`Capture Selection`, `Replace in App`), and `Live Translate` (`Off | EN | PT-BR | ES`)
- [x] Migrate toolbar, sidebar, Quick Review, and theme bridge controls to `craft::ui::display::Divider`, `craft::ui::choice::Checkbox`, `craft::ui::text::TextField`, and `craft::ui::pickers::Select` (`Bind::bound` + `Entry::new`)
- [x] Render category underlines with redundant encoding (theme colour + distinct stroke pattern + `[!]`/`[~]`/`[i]` severity markers) and interactive suggestion cards
- [x] Build bidirectional Review Pane (`Alerts`, `Goals & Score`, `Tone Profile`, `Style & Snippets`, `AI Assist`, `Citations & Similarity`) routing every mutation strictly via `Session::run`
- [x] Verify keyboard navigation (`Tab`/`Shift+Tab`/`F6`/`Escape`), active AccessKit tree, and 13 headless `egui_kittest` / control tests
- [x] Enable authenticated `craft/automation` loopback `--control` channel (`ControlOptions` + `serve` + `ControlChannel` with `--automation-read-root`/`--automation-write-root` confinement and rejection/dispatch tests)
- [x] Migrate remaining raw `egui` widgets (`ProgressBar` → `craft::ui::display::Progress`, BibTeX `TextEdit::multiline` → `TextField::lines(5)`, `on_hover_text` → inline callout, `craft::ui::style::rgba_color`, tokenized `AppColors` spacing/strokes) and pass `craft-design-lint` (`design-lint.toml`: `0 findings in 9 files`, `0 exemptions`; `clippy.toml` `check-clippy` green, with a single justified item-level `#[allow(clippy::disallowed_types)]` on `editor::show_with_rows` for `TextEditOutput::galley`)

## M4 — Multi-signal tone, hybrid AI assistance & local similarity

- [x] Expand `ToneProfile` and `inclusive_formality.rs` with formality-mismatch checks (`Formality::Formal`) and opt-in inclusive language rules (`WritingGoals::inclusive_language` in EN/PT-BR/ES)
- [x] Integrate `craft-ai-core`, `craft-ai-openai` (`OpenAiProvider`), `craft-ai-client` (`AiClient`), and `craft-ai-native` (`ConsentFile`, `HistoryFile`, `SecretStore`) with `LocalOfflineBackend` zero-network default and fail-closed consent/history/secret persistence
- [x] Integrate `EngineRegistry`/`ModelRunner` (`craft-ai-engine` via `craft-ai-client`) with streaming `sha2::Sha256` weight verification before `load()`, automatic local precedence, and `local_engines` in `ai.status`
- [x] Ship `ai.status`, `ai.consent`, `ai.rewrite`, `ai.adjustTone`, `ai.summarize`, `ai.expand`, `ai.draft`, `ai.applyResult`, `ai.discardResult` with word-level `AiDiffHunk` preview, `AI Assist` UI tab, and atomic single-step undo
- [x] Ship local N-gram/Jaccard `Similarity Check` (`similarity.check` confined by `AutomationRoots`) and 12-style citation validation/formatting (`BibTeX` parser + `citations.validate`/`citations.format` + `Citations & Similarity` UI tab)
- [x] Wire pure-Rust `RtenTextModelRunner` (`rten` `0.28.0` / `rten-tensor` `0.28.0`) verified with SHA-256 and an `.onnx` `Identity` micro-graph + tamper rejection test
- [x] Ship on-demand permissive ONNX model manifest & consent-gated SHA-256 installer (`crates/engine/src/onnx_manifest.rs`, `ai.models`, `ai.installModel`) wired to `RtenTextModelRunner`
- [ ] Publish production permissive open ONNX weight artifacts (NLP/tone/GEC/neural translation) at live release URLs in `OnnxModelManifest`

## M5 — Ecosystem integration, localization & release packaging

- [x] Author English string catalog (`locales/en/grammarcraft.tsv`), original app icon + 11 derived hicolor/ICO/1024px assets (`assets/app-icon/` attributed in `ATTRIBUTION.md`), Linux/Flatpak/Windows packaging scripts (`packaging/{env.sh,check-icons.sh,linux/,windows/}`), and `.github/workflows/release.yml`
- [x] Confirm green `release.yml` `dry-run=true` on `main` across Linux x86_64/aarch64, Windows x64/arm64, and Flatpak x86_64/aarch64 (run `46092799920`)
- [x] Ship WebExtension stdio `grammarcraft-cli native-messaging` host (4-byte LE `u32` framing, `MAX_NATIVE_MESSAGE_BYTES = 1 MiB`, safe allowlist incl. `translate.*`) as the pure-Rust backend for browser integration
- [x] Add `packaging/macos/` (`Info.plist.in`, `entitlements.plist`, `package.sh`, `verify.sh`, `import-cert.sh`) for macOS app bundling and signing
- [ ] Coordinate translations in `storytold/craft-i18n` and register `grammarcraft` in `craft-ai-agents` (`KNOWN_APPS`)

## M6+ — OS context menu & overlay, full WordCraft integration, browser extension & live translation

- [x] **OS Context-Menu Hooks & Quick Review CLI:** `grammarcraft-cli quick-review` (`--text`, `--file`, `--stdin`, `--lang`, `--audience`, `--formality`, `--apply-all`), desktop `--quick-review --file <PATH>`, `Apply All & Copy`, `Escape`, Linux XDG/Dolphin/Nautilus hooks (`packaging/linux/ai.storyteller.grammarcraft.quick-review.desktop`, `install-quick-review.sh`), and per-user Windows Explorer context-menu registration (`packaging/windows/register-context-menu.ps1`)
- [x] **Live Input Translation Core & Desktop UI (`translate.live`):** `LiveTranslationConfig` / `TranslationResult` in `core`, `LocalOfflineTranslator` (`pt`/`en`/`es`) + `translate_with_cloud` under `ConsentLedger` with atomic undo (`translate.configure`, `translate.live`, `translate.status`), `native-messaging` allowlist, and `Live Translate` (`Off | EN | PT-BR | ES`) selector in main toolbar and `--quick-review` triggering on sentence completion with immediate `Undo`
- [x] **Direct OS Overlay Base in Pure Rust (`os_bridge.rs`, `overlay.*`, `--overlay`):** `OsTextBridge`, `PlatformOsBridge` (Linux `AT-SPI2`/clipboard, Windows `UIA`/clipboard, macOS `AX`/clipboard, zero `unsafe`), `MockOsTextBridge`, `overlay.status`/`overlay.capture`/`overlay.apply` (42 commands total), and `--overlay` anchored floating UI (`AlwaysOnTop`, `ViewportCommand::OuterPosition`, `Capture Selection`, `Replace in App`) combined with `translate.live`
- [x] **Global Hotkey Listener & CLI Trigger (`hotkey.rs`, `hotkey-overlay`):** `HotkeyBinding`, `GlobalHotkeyListener`, multi-OS zero-`unsafe` `PlatformHotkeyListener`, `MockHotkeyListener`, `run_hotkey_overlay_once`, and `grammarcraft-cli hotkey-overlay` (`--hotkey`, `--once`, `--mock-trigger`, `--mock-text`)
- [x] **WordCraft Control Bridge & Editor Overview (`wordcraft_bridge.rs`, `de7667c` PR #29 + `batistalucasv/wordcraft#204` `f3f91f8`):** pure-Rust `WordCraftControlBridge` loopback TCP client (`127.0.0.1`, 2s timeout, 4 KiB bounded `control-key.local-*` token auth, `ui.inspect`/`document.inspect`/`edit.copy`/`text.insert`, clean OS bridge fallback) wired into `PlatformOsBridge`, paired with WordCraft fork `review.editorOverview`, `review.applyEditorFix`, and `Home › Editor` Writing Overview pane (score, Flesch Reading Ease, reading time, tone, category filters, `Jump`, and 1-click fixes via `grammarcraft-cli quick-review` with `wordcraft_proof` fallback)
- [ ] **Optional Direct In-Process Native Crate Adapters:** dedicated-crate `UIA` (Windows), `AXUIElement` (macOS), and `AT-SPI2` (Linux) adapters without subprocesses (`unsafe` isolated outside L0–L2, zero JS/Electron/webview) if needed in the future
- [ ] **M6.2 — Dedicated WordCraft Ribbon Tab (`Writing` alongside `Citations`):** add a top-level `Writing` ribbon tab in `wordcraft` (mirroring `Citations` in `wordcraft/crates/engine/src/ribbon.rs` `TABS`) with dedicated groups for Overview / Step-by-Step (F7), `Apply All` Safe Fixes, Real-Time Toggle, Writing Goals (`Audience`, `Formality`, `Context`, `Purpose`), Style Guide Presets (`Academic`, `Technical`, `Marketing`, `Concise`) & JSON I/O, Tone/Clarity filters, and Personal Dictionary
- [ ] **M6.2 — Real-Time WordCraft Correction, Tuning & Live Feedback:** debounced real-time re-analysis on document edits (`ime_body_epoch` change) updating Writing Score, Flesch Reading Ease, category counts, inline underlines (`Spelling`, `Grammar`, `Clarity`, `Style`, `Tone`), and issue cards automatically without manual `Refresh`; live goal/style tuning in the ribbon/pane immediately re-scoring and updating suggestions, plus 1-click single and bulk (`Apply All`) fixes with atomic undo and inline canvas hover/context cards
- [ ] **M6.2 — In-App Live Translation in WordCraft (`translate.live`):** target language selector (`Off | EN | PT-BR | ES`) directly in the dedicated `Writing` ribbon tab and Writing Assistant pane for sentence-completion live translation (`LocalOfflineTranslator` / consent-gated provider) and selection translation with atomic undo and formatting preservation
- [ ] **Upstream `craft-proof` Sync (`storytold/craft-libs#3975` → `wordcraft`):** merge `storytold/craft-libs#3975` (`craft-proof` upstreaming) and bump `craft-proof` in `wordcraft` so shared deterministic rules live natively in `craft-libs`
- [ ] **Browser Extension (WASM + Native Messaging):** open RFC in `storytold/craft-contrib` (Rule 11) for a minimal browser extension shim consuming `grammarcraft-cli native-messaging` and the `wasm32` `grammarcraft-core`/`grammarcraft-rules` kernel

## Deliberately not planned (without dedicated RFC)

- **Handwritten JS/TS browser extension or Electron/webview shell without an approved `storytold/craft-contrib` RFC:** governed by Rust-only Rule 11.
- **Proprietary web-wide scraping for plagiarism:** violates privacy, licensing, and clean-room boundaries; external web similarity is only considered later via opt-in `SimilarityProvider` connectors with explicit user credentials and consent.
- **Calibrating scores against proprietary product outputs:** blocked by `standards/clean-room.md` (§ *Measurements*).

## Progress log

| Date | Milestone | What changed |
| --- | --- | --- |
| 2026-11-27 | M0 | Instantiated from `craft-template` (`42f4fb7`), pushed `main` to `batistalucasv/grammarcraft`, and initialized `clean-room/` records, `docs/feature-names.md`, `docs/target-app-parity.md`, `docs/gaps.md`, and `docs/roadmap.md` |
| 2026-11-27 | M0/M1 | PR #1 merged (`65136ca`): `Document`, `TextSpan`, `WritingGoals`, `TextStats`, `CoreError`, 5 commands, CLI tests, and `AGENTS.md` `craft-agents` migration (`RFC-0072`) |
| 2026-11-27 | M1 | PR #2 merged (`78766d4`): L0 review/metrics/glossary types, L1 `grammarcraft-rules` (`craft-proof`, incremental cache, clarity/readability/`WritingScore`/`ToneProfile`), L2 undo/redo, `craft-atomic` persistence, `AutomationRoots`, 14 `CommandSpec`s, and CLI `check` / `mcp` |
| 2026-11-27 | M2 | PR #3 merged (`d932c0e`): `deny.toml` SPDX allowlist, L0 `StyleGuide`/`SnippetCatalog`/`CUSTOM.DIC` UTF-16LE+UTF-8, L1 EN/PT-BR contextual confusables + regional variants + linear-time `regex` evaluator, and 9 `style.*`/`snippet.*`/`dict.*` commands (23 total) |
| 2026-11-27 | M1/M2 | PR #4 merged: `.docx` read/write via `craft-docx` + `craft-wordmodel` (`doc.open`, `doc.save`, `check`), Spanish (`es*`) contextual paronym rules, and clarity language isolation |
| 2026-11-27 | M3 | PR #5 merged (`ec52b11`, Linux UI packages in `ci.yml`); PR #6 merged (`8166126`): native `egui` desktop app (`apps/grammarcraft`), `storytold/egui` + `storytold/winit` pins, 5 `egui_kittest` + AccessKit tests |
| 2026-11-27 | M4 | PR #7 merged (`6df24cd`): `craft-ai-core`/`craft-ai-openai`/`craft-ai-client`, `inclusive_formality.rs`, `similarity.rs`, 12 citation styles + BibTeX, 12 new commands (35 total), and `AI Assist` / `Citations & Similarity` desktop tabs (7 UI tests) |
| 2026-11-27 | M5 | PR #8 merged (`a10f1f6`): `craft-ai-native` (`ConsentFile`, `HistoryFile`, `SecretStore`), loopback `--control`, `locales/en/grammarcraft.tsv`, `assets/app-icon/grammarcraft.svg`, `packaging/linux/*`; PR #9 merged (`a377174`): `.github/workflows/release.yml` |
| 2026-11-27 | M2/M3/M4 | PR #10 merged (`b002e5e`): `EngineRegistry`/`ModelRunner` with `sha2` SHA-256 verification and `local_engines` status, `crates/rules/src/upstream_ready.rs` (`check_text`), and `craft::ui` (`Divider`, `Checkbox`, `TextField`, `gamma_multiply`) migration; PR #11 merged (`449c02d`): `workflow_dispatch` `dry-run` input in `release.yml` |
| 2026-11-27 | M5 | PR #12 merged (`0af3dbf`): `-V`/`--version` in `grammarcraft-cli`, 12 app icons in `assets/app-icon/` (`ATTRIBUTION.md`), `packaging/env.sh`, `check-icons.sh`, Linux/Flatpak/Windows packaging scripts; PR #13 merged (`38c5d29`) and `release.yml` `dry-run=true` passed on `main` (run `46092799920`) |
| 2026-11-27 | M3/M5/M6 prep | PR #14 merged (`9bcc4f3`): `review.apply_all` (36 commands), floating `--quick-review` mode, `grammarcraft-cli native-messaging`, `wasm32-unknown-unknown` verification of `core`/`rules`, and M6+ roadmap |
| 2026-11-27 | M6-2 | PR #15 merged (`b44878d`): `grammarcraft-cli quick-review`, desktop `--quick-review --file`, `Apply All & Copy`, `Escape`, and Linux/Windows OS context-menu hooks |
| 2026-11-28 | M6-3 | PR #16 merged (`b8f76fe`): real-time live translation (`LiveTranslationConfig`, `TranslationResult`, `LocalOfflineTranslator` `pt`/`en`/`es`, `translate_with_cloud` under `ConsentLedger`, `translate.configure`/`live`/`status` — 39 commands, `native-messaging` allowlist, and `Live Translate` UI selector) |
| 2026-11-28 | M6-4 | PR #17 merged (`f4716d7`): pure-Rust direct OS overlay bridge (`os_bridge.rs`: `OsTextBridge`, `PlatformOsBridge`, `MockOsTextBridge`), `overlay.status`/`capture`/`apply` (42 commands), anchored `--overlay` UI, and Draft Release `v0.1.0` created |
| 2026-11-28 | M6-5 | PR #18 merged (`54b1f40`): global hotkey listener (`hotkey.rs` + `grammarcraft-cli hotkey-overlay`), deep EN/PT-BR/ES grammar (`grammar_deep.rs`), nominalizations/monotonous rhythm (`clarity.rs`/`scoring.rs`), `RtenTextModelRunner` (`rten` `0.28.0` ONNX), and `clean-room/` derivation/freeze/verification records |
| 2026-11-28 | M6-6 | PR #19 merged (`e438f1a`): CLI `--format text\|json\|sarif` (SARIF 2.1.0 in `output.rs`), `craft-text` (`segment`) UAX #14/#29 segmentation (`segmentation.rs`), `craft::ui::pickers::Select` migration (`apps/grammarcraft`), and `packaging/macos/` |
| 2026-11-28 | M6-7 | PR #20 merged (`430efd2`): EN/PT-BR/ES `clarity.vague_verb` & `style.weak_modifier` tables, full 4-axis `WritingGoals` modulation, and 39-case clean-room GEC & clarity benchmark (`crates/rules/src/benchmark.rs`: TP 43 / FP 0 / FN 0, Precision/Recall/F0.5 `1.0000`) |
| 2026-11-28 | M6-8 | PR #21 merged (`34ee0ed`): rich `.docx` formatting preservation (`Session::rich_docx` + `crates/engine/src/docx_sync.rs` preserving `CharProps`, `ParaProps`, styles, numbering, headers/footers/parts) |
| 2026-11-28 | M6-9 | PR #22 merged (`719822f`): enforced `craft-design-lint` (`design-lint.toml` `0 findings in 9 files`, `0 exemptions`; `clippy.toml` `check-clippy` green), migrated `Progress`/`TextField::lines(5)`/`rgba_color`/tokenized `AppColors` |
| 2026-11-28 | M6-10 | PR #23 merged (`2f6c264`): permissive ONNX model manifest & consent-gated atomic SHA-256 installer (`onnx_manifest.rs`, `ai.models`/`ai.installModel` — 44 commands) and `os_bridge.rs` 2s bounded child timeout + `MockOsTextBridge` in `hostile_parameters_never_panic` |
| 2026-11-28 | M6-11 | Verified `main` branch protection (`enforce_admins: true`, `gate / gate (ubuntu-24.04)` + `house-rules / House rules match craft-contrib`) and completed M0 owner-list & 3-unrelated-product Rule 4 audit in `docs/feature-names.md` |
| 2026-11-30 | M6+ / M6.2 | PR #29 merged (`de7667c`): `WordCraftControlBridge` loopback `--control` adapter (`crates/engine/src/wordcraft_bridge.rs`), paired with `batistalucasv/wordcraft#204` (`f3f91f8`: `review.editorOverview`, `review.applyEditorFix`, `Home › Editor` Writing Overview pane); updated M6.2 roadmap for dedicated `Writing` ribbon tab, real-time feedback/tuning, and in-app `translate.live` |
