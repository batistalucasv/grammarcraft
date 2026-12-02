---
name: Bug report
about: Report a bug, false positive/negative, crash, or integration issue in GrammarCraft
title: "[bug]: "
labels: ["bug"]
assignees: ""
---

## Summary
A short, clear description of what went wrong.

## Environment
- **OS & version:** (e.g. Ubuntu 24.04, Windows 11, macOS 15)
- **Mode:** (choose all that apply: `Desktop`, `Local Daemon (127.0.0.1)`, `WASM (Browser Extension)`, `Native Messaging`, `CLI`, `MCP`)
- **Browser / host app (if applicable):** (e.g. Firefox 135, Chromium 132, Google Docs, WordCraft)
- **Language / locale:** (e.g. `pt-BR`, `en-US`, `es`, `auto`)
- **GrammarCraft version / commit:** (output of `grammarcraft-cli --version` or commit SHA)
- **Local ONNX specialist loaded (if any):** (e.g. none, `active-pt-br`, `active-en-us`)

## Steps to Reproduce
1. ...
2. ...
3. ...

## Sample Input (if applicable)
```text
Paste the minimal sentence or paragraph that reproduces the issue.
```

## Expected Behavior
What you expected GrammarCraft to do or suggest.

## Actual Behavior
What happened instead (include rule ID, wrong span/suggestion, error code, or UI glitch).

## Logs / Screenshots
Attach relevant `grammarcraft-cli` output, `journalctl --user -u grammarcraft-api.service` logs, or screenshots (redact personal data).
