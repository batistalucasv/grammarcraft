<p align="center">
  <img src="assets/app-icon/hicolor/256x256/apps/ai.storyteller.grammarcraft.png" width="128" height="128" alt="GrammarCraft icon: an engraved macaw on a blue tile">
</p>

<h1 align="center">GrammarCraft</h1>

<p align="center">
  <b>Writing assistance and proofing; an open-source, clean-room grammar and clarity assistant, built in pure Rust.</b>
</p>

<p align="center">
  A fast, offline-first writing assistant with incremental proofing, clarity &amp; tone analysis,
  sentence rewrites, live translation, and an explicit integration API. It runs natively on
  macOS, Windows and Linux, and in the browser via WebAssembly.
</p>

<p align="center">
  <img alt="Status: in active development" src="https://img.shields.io/badge/status-in%20active%20development-317ae9?style=flat-square">
  <img alt="Written in pure Rust" src="https://img.shields.io/badge/pure-Rust-1f5bb5?style=flat-square&logo=rust&logoColor=white">
  <img alt="Runs on macOS, Windows, Linux and the web" src="https://img.shields.io/badge/runs%20on-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux%20%C2%B7%20Web-555555?style=flat-square">
  <img alt="MCP, CLI and HTTP/stdio API for agents" src="https://img.shields.io/badge/agents-MCP%20%C2%B7%20CLI%20%C2%B7%20API-555555?style=flat-square">
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-555555?style=flat-square">
</p>

<p align="center">
  <a href="docs/api-surface.md"><b>Integration API</b></a> ·
  <a href="docs/architecture.md">Architecture</a> ·
  <a href="docs/roadmap.md">Roadmap</a> ·
  <a href="https://github.com/storytold">Craft Ecosystem</a>
</p>

<br>

> [!NOTE]
> **Built on the Craft architecture.** GrammarCraft follows the clean-room, pure-Rust Craft
> template and [`storytold/craft-libs`](https://github.com/storytold/craft-libs), exposing an
> explicit [`docs/api-surface.md`](docs/api-surface.md) so external apps (`WordCraft`, `MailCraft`,
> browsers, and editors) can connect without embedding GrammarCraft internals.

<p align="center">
  <a href="#why-grammarcraft">Why GrammarCraft</a> ·
  <a href="#what-works-today">What works today</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#for-agents">For agents</a> ·
  <a href="#architecture-and-status">Architecture &amp; status</a> ·
  <a href="#downloads">Downloads</a> ·
  <a href="#the-crafting-apps">The Crafting Apps</a> ·
  <a href="#license-and-credits">License</a>
</p>

## Why GrammarCraft

- **Clean-room &amp; offline.** Deterministic proofing, SymSpell PT-BR lexicon, contextual rules,
  clarity/tone analysis, and local ONNX GECToR specialists (`rten`) run locally with no cloud
  lock-in. Clean-room provenance is recorded in [`clean-room/`](clean-room/).
- **Multilingual.** Built-in proofing and contextual rules for **English**, **Portuguese (PT-BR)**,
  and **Spanish**, plus regional variant checks and consent-gated `translate.live` (`Off | EN | PT-BR | ES`).
- **Fast.** Sentence and paragraph analysis is cached incrementally in `grammarcraft-rules` with
  UTF-8-safe offset mapping and UAX #14/#29 segmentation (`craft-text`).
- **Everywhere.** Native `egui` desktop app (`--quick-review`, `--overlay`, and full editor),
  persistent `grammarcraft-cli api` daemon, browser extension (Firefox MV2 / Chromium MV3 with
  WASM fallback), and `WordCraftControlBridge` (`--control`).
- **Agent-native.** Every action is one of **57** registered `CommandSpec` commands dispatched
  through `Session::run`—driving the desktop UI, CLI, HTTP/stdio `api` daemon, WebExtension
  `native-messaging`, and root-confined **MCP** server identically.
- **Open.** MIT OR Apache-2.0, zero `unsafe` (`unsafe_code = "forbid"`), panic-free production
  crates, and third-party licences gated by [`deny.toml`](deny.toml).

## What works today

| Area | Highlights |
|---|---|
| **Proofing &amp; Lexicon** | Incremental deterministic analysis, everyday PT-BR + SymSpell lexicon (`pt_br_everyday.rs`, `pt_br_lexicon.rs`), contextual EN/PT-BR/ES rules, deep grammar (`grammar_deep.rs`), regional variants, punctuation/typography, linear-time `regex` `StyleGuide` evaluator, `CUSTOM.DIC` personal dictionary |
| **Clarity, Tone &amp; Rewrite** | Off-hot-path Clarity &amp; Tone scoring (`clarity_tone.rs`), sentence rewrites (`rewrite.rs`), inclusive/formality rules, readability metrics, writing goals, local similarity (`check_local_similarity`), 12 `CitationStyle`s + BibTeX |
| **Local AI &amp; Specialists** | Shared local ONNX GECToR specialist discovery (`rten 0.28.0`, 2-pass sentence chunking/cache), `craft-ai-native` storage, consent-gated `LocalOfflineBackend` and `CraftProviderBackend`, `compute_word_diff` proposals |
| **Live Translate** | `translate.live` and `translate.configure` (`Off \| EN \| PT-BR \| ES`), translating completed sentences on `.`, `!`, `?`, `\n` with immediate `Undo` |
| **Desktop &amp; Overlay Modes** | Native `egui`/`eframe` app (light/dark themes, 6-tab Review Pane incl. `AI Assist` &amp; `Citations &amp; Similarity`, AccessKit), floating `460x540` `--quick-review` (`Apply All`, `Apply All &amp; Copy`, `Paste &amp; Review`), anchored `--overlay` (`Capture Selection` / `Replace in App` via zero-`unsafe` `OsTextBridge`) |
| **Browser Extension** | Firefox MV2 &amp; Chromium MV3 (`apps/grammarcraft-browser-extension`), Shadow DOM overlay, idle-only proofing, Google Docs adapter, Local Daemon (`127.0.0.1`) + WASM fallback + `native-messaging` host |
| **Integration &amp; Agents** | **57** commands (`doc.*`, `history.*`, `goals.set`, `stats.measure`, `review.*`, `dict.*`, `style.*`, `snippet.*`, `ai.*`, `similarity.check`, `citations.*`, `translate.*`, `overlay.*`, `dataset.*`, `model.*`), SARIF 2.1.0 (`--format sarif`), persistent `api` daemon, `--control` loopback server, root-confined `mcp` |
| **Files &amp; Benchmarks** | `.docx` (rich formatting via `craft-docx` + `craft-wordmodel`), `.grammarcraft.json`, `.txt`, `.md`; frozen 10,000-sentence PT-BR human writing benchmark (`benchmarks/`, `F0.5 = 0.9432` with `PT-BR v4-distill`) |

## Quick start

```sh
git clone https://github.com/batistalucasv/grammarcraft
cd grammarcraft

cargo run -p grammarcraft                                  # full desktop app
cargo run -p grammarcraft -- --quick-review --text "Their going to the office."
cargo run -p grammarcraft -- --quick-review --file path/to/notes.md
cargo run -p grammarcraft -- --overlay                     # anchored OS overlay
cargo run -p grammarcraft -- --control 0 --control-token-file /path/to/token \
  --automation-read-root ./docs --automation-write-root ./docs

cargo run -p grammarcraft-cli -- commands                  # list all 57 commands
cargo run -p grammarcraft-cli -- quick-review --text "Their going to the office." --apply-all
cargo run -p grammarcraft-cli -- check path/to/document.docx --format sarif
cargo run -p grammarcraft-cli -- translate --target en --text "Olá, bom dia." --format json
cargo run -p grammarcraft-cli -- api --listen 127.0.0.1:7985 --token local-dev-token
cargo xtask ci                                             # fmt, clippy, tests, layers, assets
```

<details>
<summary>More CLI &amp; native-messaging commands</summary>

```sh
cargo run -p grammarcraft-cli -- --version
cargo run -p grammarcraft-cli -- run doc.set_text '{"text":"Olá, bom dia."}'
cargo run -p grammarcraft-cli -- run translate.live '{"target_lang":"en","apply":true}'
cargo run -p grammarcraft-cli -- quick-review --text "Their going to the office." --format sarif
cargo run -p grammarcraft-cli -- api --stdio
cargo run -p grammarcraft-cli -- native-messaging
cargo run -p grammarcraft-cli -- hotkey-overlay --hotkey Ctrl+Shift+G --once --mock-trigger --mock-text "Their going."
```

- `grammarcraft-cli quick-review` accepts `--text <TEXT>`, `--file <PATH>`, or `--stdin` (bounded by `MAX_DOCUMENT_BYTES`), optional `--lang`/`--audience`/`--formality` goals, and outputs compact JSON (`language`, `stats`, `issues`, `score`, `tone`) or corrected text with `--apply-all`.
- `grammarcraft-cli translate` accepts `--target <en|pt-BR|es>`, `--text <TEXT>` or `--stdin`, and `--format json|text` wrapping `translate.configure` + `translate.live`.
- `native-messaging` runs a 4-byte little-endian `u32` length-prefixed JSON stdio host (`MAX_NATIVE_MESSAGE_BYTES = 1 MiB`) restricted to a safe command allowlist via `Session::run`.

</details>

### For agents

Register the root-confined MCP server with Claude Code or any MCP client (`mcp` refuses to start
unless both `--automation-read-root` and `--automation-write-root` are supplied):

```sh
claude mcp add grammarcraft -- /path/to/grammarcraft-cli mcp \
  --automation-read-root /work/project --automation-write-root /work/project
```

The integration surface and command contract are documented in [`docs/api-surface.md`](docs/api-surface.md).

## Architecture and status

GrammarCraft is structured as strict downward-pointing layers enforced by `cargo xtask layers`
(`grammarcraft` / `grammarcraft-cli` &rarr; `engine` &rarr; `rules` &rarr; `core`):

| Path | What lives there | Rule it enforces |
|---|---|---|
| `crates/core` | `Document`, `TextSpan`, `WritingGoals`, `LiveTranslationConfig`, `Issue`, `ReadabilityMetrics`, `WritingScore`, `ToneProfile`, `PersonalDictionary`, `StyleGuide`, `SnippetCatalog`, `SimilarityReport`, 12 `CitationStyle`s, `AiProposal`, `CoreError` | L0: no I/O, no `serde_json`, no UI, `wasm32`-clean, bounded input, no panics |
| `crates/rules` | `AnalysisEngine`, sentence/paragraph cache, `case_fold.rs`, `craft-proof` adapter, `craft-text` UAX #14/#29 segmentation, PT-BR SymSpell, `rewrite.rs`, `clarity_tone.rs`, contextual &amp; deep grammar, `StyleGuide` evaluator, local GECToR tagger, `check_local_similarity` | L1: pure deterministic analysis (`core`, `craft-proof`, `craft-text`, `regex`), `wasm32`-clean |
| `crates/engine` | `Session`, **57** `CommandSpec` commands, `Registry`, bounded undo/redo, `io` (`craft-atomic`, `.docx` via `craft-docx` + `craft-wordmodel`), `AutomationRoots`, `gector_onnx.rs`, `ai` (`rten 0.28.0` + `craft-ai-native`), `translate`, `os_bridge` + `wordcraft_bridge`, `hotkey` | L2: every action is a command; parameters, paths, weights, and AI consent are validated once |
| `apps/grammarcraft` | Native `egui`/`eframe` desktop app, `--quick-review`, `--overlay`, `Live Translate`, `design-lint.toml` (`0 findings`, `0 exemptions`), AccessKit, `--control` loopback server | Front end: all mutations routed through `Session::run` |
| `apps/grammarcraft-cli` | `commands`, `run`, `check` (`text\|json\|sarif`), `quick-review`, `clarity-tone`, `translate`, `dataset`, `model`, `stats`, persistent `api` daemon (`32`-client cap, XDG `CUSTOM.DIC`), `mcp`, `native-messaging`, `hotkey-overlay` | Front end: stays thin; behaviour lives in `grammarcraft-engine` |
| `apps/grammarcraft-browser-extension` | Firefox MV2 &amp; Chromium MV3, Shadow DOM overlay, Google Docs adapter, Local Daemon (`127.0.0.1`) + WASM fallback | Excluded from workspace Cargo glob; logic stays in Rust |
| `benchmarks/` | Frozen 10,000-sentence PT-BR human writing benchmark (`pt_br_human_10k.jsonl.gz`, `run_ptbr_10k.py`) | Standard leak-free PT-BR evaluation gate (`pt-br-10k-v1`) |
| `xtask/` &amp; `locales/` | `ci`, `layers`, `assets`, `wasm`, `ext`, `python`, `deny`; `locales/en/grammarcraft.tsv` | Quality gates &amp; `storytold/craft-i18n`-compatible string catalog |
| `packaging/` &amp; `clean-room/` | Linux/macOS/Windows installers, `systemd --user` daemon, Quick Review `.desktop`, icon checks; clean-room provenance &amp; verification records | All assets attributed in [`ATTRIBUTION.md`](ATTRIBUTION.md) |

**Core invariants:**
1. **Never crash.** `#![deny(clippy::unwrap_used, …)]` in every production crate root, `unsafe_code = "forbid"`, errors returned with `?`, and all external input bounded before allocating.
2. **Everything is a command.** Every user-visible action is a `CommandSpec` dispatched through `Session::run`.
3. **Layers point downward.** `cargo xtask layers` fails on upward, lateral, or unregistered workspace dependencies.

For detailed plans and parity tracking, see [`docs/roadmap.md`](docs/roadmap.md),
[`docs/target-app-parity.md`](docs/target-app-parity.md), [`docs/gaps.md`](docs/gaps.md),
[`docs/feature-names.md`](docs/feature-names.md), and [`CHANGELOG.md`](CHANGELOG.md). Agent and
contributor rules live in [`AGENTS.md`](AGENTS.md).

## Downloads

Prebuilt artifacts and checksums are published on GitHub in the
[latest release](https://github.com/batistalucasv/grammarcraft/releases/latest)
([all releases](https://github.com/batistalucasv/grammarcraft/releases)).

| Platform | Packages &amp; Formats | Notes |
|---|---|---|
| **Windows** | `.msi` installer (WiX v5), portable &amp; symbols `.zip`, Explorer context-menu script | `packaging/windows/` |
| **macOS** | `.app` bundle, `Info.plist`, entitlements, notarization/verification scripts | `packaging/macos/` |
| **Linux** | `.AppImage`, `.flatpak`, `.deb`, `.rpm`, `.tar.gz`, `systemd --user` daemon, Quick Review `.desktop` | `packaging/linux/` |
| **Browser** | Firefox Manifest V2 &amp; Chromium Manifest V3 extension (Local Daemon + WASM fallback) | `apps/grammarcraft-browser-extension/` |

## The Crafting Apps

GrammarCraft is built on the Craft template and [`storytold/craft-libs`](https://github.com/storytold/craft-libs),
designed to interoperate with the **Crafting Apps** ecosystem from [ArtCraft](https://getartcraft.com/):

| | App | What it's for | Code | Learn more |
|:-:|---|---|---|---|
| <img src="assets/app-icon/hicolor/64x64/apps/ai.storyteller.grammarcraft.png" alt="" width="32" height="32"> | **GrammarCraft** | Writing assistance, proofing, clarity &amp; live translation | [GitHub](https://github.com/batistalucasv/grammarcraft) | [API Surface](docs/api-surface.md) |
| <img src="https://raw.githubusercontent.com/storytold/wordcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.wordcraft.png" alt="" width="32" height="32"> | **WordCraft** | Word processing and documents | [GitHub](https://github.com/storytold/wordcraft) | [Website](https://getartcraft.com/apps/wordcraft) |
| <img src="https://raw.githubusercontent.com/storytold/photocraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.photocraft.png" alt="" width="32" height="32"> | **PhotoCraft** | Image editing: layers, masks, type and real PSD files | [GitHub](https://github.com/storytold/photocraft) | [Website](https://getartcraft.com/apps/photocraft) |
| <img src="https://raw.githubusercontent.com/storytold/vectorcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.vectorcraft.png" alt="" width="32" height="32"> | **VectorCraft** | Vector illustration | [GitHub](https://github.com/storytold/vectorcraft) | [Website](https://getartcraft.com/apps/vectorcraft) |
| <img src="https://raw.githubusercontent.com/storytold/filmcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.filmcraft.png" alt="" width="32" height="32"> | **FilmCraft** | Video editing, color and sound | [GitHub](https://github.com/storytold/filmcraft) | [Website](https://getartcraft.com/apps/filmcraft) |
| <img src="https://raw.githubusercontent.com/storytold/lightcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.lightcraft.png" alt="" width="32" height="32"> | **LightCraft** | Photo library and raw development | [GitHub](https://github.com/storytold/lightcraft) | [Website](https://getartcraft.com/apps/lightcraft) |
| <img src="https://raw.githubusercontent.com/storytold/pdfcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.pdfcraft.png" alt="" width="32" height="32"> | **PdfCraft** | Reading, organizing and protecting PDFs | [GitHub](https://github.com/storytold/pdfcraft) | [Website](https://getartcraft.com/apps/pdfcraft) |
| <img src="https://raw.githubusercontent.com/storytold/effectcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.effectcraft.png" alt="" width="32" height="32"> | **EffectCraft** | Motion graphics and visual effects | [GitHub](https://github.com/storytold/effectcraft) | [Website](https://getartcraft.com/apps/effectcraft) |
| <img src="https://raw.githubusercontent.com/storytold/designcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.designcraft.png" alt="" width="32" height="32"> | **DesignCraft** | Page layout and publishing | [GitHub](https://github.com/storytold/designcraft) | [Website](https://getartcraft.com/apps/designcraft) |
| <img src="https://raw.githubusercontent.com/storytold/figcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.figcraft.png" alt="" width="32" height="32"> | **FigCraft** | Interface design and prototyping | [GitHub](https://github.com/storytold/figcraft) | [Website](https://getartcraft.com/apps/figcraft) |
| <img src="https://raw.githubusercontent.com/storytold/soundcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.soundcraft.png" alt="" width="32" height="32"> | **SoundCraft** | Audio recording and editing | [GitHub](https://github.com/storytold/soundcraft) | [Website](https://getartcraft.com/apps/soundcraft) |
| <img src="https://raw.githubusercontent.com/storytold/deckcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.deckcraft.png" alt="" width="32" height="32"> | **DeckCraft** | Presentations and slide decks | [GitHub](https://github.com/storytold/deckcraft) | [Website](https://getartcraft.com/apps/deckcraft) |
| <img src="https://raw.githubusercontent.com/storytold/cadcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.cadcraft.png" alt="" width="32" height="32"> | **CADCraft** | Computer-aided design | [GitHub](https://github.com/storytold/cadcraft) | [Website](https://getartcraft.com/apps/cadcraft) |
| <img src="https://raw.githubusercontent.com/storytold/gridcraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.gridcraft.png" alt="" width="32" height="32"> | **GridCraft** | Spreadsheets and data | [GitHub](https://github.com/storytold/gridcraft) | [Website](https://getartcraft.com/apps/gridcraft) |
| <img src="https://raw.githubusercontent.com/storytold/texturecraft/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.texturecraft.png" alt="" width="32" height="32"> | **TextureCraft** | 3D texture painting | [GitHub](https://github.com/storytold/texturecraft) | [Website](https://getartcraft.com/apps/texturecraft) |
| <img src="https://raw.githubusercontent.com/storytold/craft-anything/main/assets/app-icon/hicolor/64x64/apps/ai.storyteller.craft-anything.png" alt="" width="32" height="32"> | **Craft Anything** | See how any software works, then build your own | [GitHub](https://github.com/storytold/craft-anything) | [Website](https://getartcraft.com/apps/craft-anything) |
| <img src="https://raw.githubusercontent.com/tangency-labs/solidcraft/main/assets/icons/app/linux/exports/hicolor/64x64/apps/io.tangencylabs.solidcraft.png" alt="" width="32" height="32"> | **SolidCraft** | Parametric 3D CAD by Tangency Labs (community app) | [GitHub](https://github.com/tangency-labs/solidcraft) | |

## Star history

[![Star History Chart](https://api.star-history.com/svg?repos=batistalucasv/grammarcraft&type=Date&legend=top-left)](https://www.star-history.com/?repos=batistalucasv%2Fgrammarcraft&type=date&legend=top-left)

## License and credits

GrammarCraft is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
Required notices are in [NOTICE](NOTICE), and third-party dependency licence rules are enforced by
[`deny.toml`](deny.toml).

Bundled icons, benchmarks and other assets keep their own open licenses; each one is listed
with its author, source and license in [`ATTRIBUTION.md`](ATTRIBUTION.md) (and [`docs/licenses-and-sources.md`](docs/licenses-and-sources.md)).

The app icon (an engraved macaw on GrammarCraft blue, `#317ae9`) is original artwork; its files
are in [`assets/app-icon/`](assets/app-icon/).
