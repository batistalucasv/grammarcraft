## Summary
Briefly describe what this PR changes and why.

Closes #

## Changes
- ...

## Verification Checklist
- [ ] `cargo xtask ci` passes (`fmt --check`, `clippy -D warnings`, `nextest`, `layers`, `assets`)
- [ ] `cargo check -p grammarcraft-core -p grammarcraft-rules --target wasm32-unknown-unknown` passes (when touching L0/L1)
- [ ] `pt-br-10k-v1` benchmark (`python3 benchmarks/run_ptbr_10k.py --workers 8`) evaluated and reported below (when touching rules, lexicon, fusion, or ONNX inference)
- [ ] Browser extension smoke test (`node apps/grammarcraft-browser-extension/smoke-test.mjs`) passes (when touching `apps/grammarcraft-browser-extension/`)
- [ ] Docs updated when changing commands, API endpoints, flags, or architecture

### Benchmark Results (if applicable)
| Metric | Before | After |
| :--- | :---: | :---: |
| Precision | | |
| Recall | | |
| **F0.5** | | |
| Clean Control FP (/3,000) | | |

## Clean-Room & House Rules Confirmation
- [ ] Production crates preserve `#![forbid(unsafe_code)]` and contain no `unwrap`, `expect`, `panic!`, `todo!`, or `unimplemented!`.
- [ ] All external inputs remain bounded before allocation.
- [ ] All code, rules, lexicons, datasets, and models follow clean-room provenance with commercial-safe permissive SPDX licenses (`deny.toml`, `docs/licenses-and-sources.md`).
