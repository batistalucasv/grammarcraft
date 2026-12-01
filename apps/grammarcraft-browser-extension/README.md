# GrammarCraft Browser Extension (WASM-First Shim)

Minimal WebExtension (Manifest V3 for Chromium/Chrome/Edge + Firefox) whose entire proofing, readability, scoring, and style-guide logic runs in Rust:

- **Default mode (`wasm`):** compiles [`wasm/`](wasm/Cargo.toml) (`grammarcraft-core` + `grammarcraft-rules`) to `wasm32-unknown-unknown` and executes locally inside the extension worker with zero network requests and no desktop process required.
- **Optional desktop mode (`native`):** requests the optional `nativeMessaging` browser permission and connects to `grammarcraft-cli native-messaging` (`ai.storyteller.grammarcraft`) for `translate.live` and desktop-backed sessions.

## Build & Load Unpacked

1. Ensure the `wasm32-unknown-unknown` target is installed:
   ```bash
   rustup target add wasm32-unknown-unknown
   ```
2. Build the extension bundle:
   ```bash
   ./apps/grammarcraft-browser-extension/build.sh
   ```
3. Load `apps/grammarcraft-browser-extension/dist/` as an unpacked extension in Chrome/Edge (`chrome://extensions`) or temporary add-on in Firefox (`about:debugging`).

## Optional Native Messaging Host

Point `path` in [`native-messaging/ai.storyteller.grammarcraft.chromium.json`](native-messaging/ai.storyteller.grammarcraft.chromium.json) or [`native-messaging/ai.storyteller.grammarcraft.firefox.json`](native-messaging/ai.storyteller.grammarcraft.firefox.json) to a wrapper script invoking `grammarcraft-cli native-messaging`.
