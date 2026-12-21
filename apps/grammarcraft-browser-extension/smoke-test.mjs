import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const dir = path.dirname(fileURLToPath(import.meta.url));
const wasmPath = path.join(dir, "dist", "grammarcraft_wasm.wasm");
const bytes = fs.readFileSync(wasmPath);
const { instance } = await WebAssembly.instantiate(bytes, {});
const { memory, gc_alloc, gc_dealloc, gc_analyze_json, gc_clarity_tone_json, gc_rewrite_json } =
  instance.exports;

function callWasm(fn, payload) {
  const encoded = new TextEncoder().encode(JSON.stringify(payload));
  const inPtr = gc_alloc(encoded.length);
  assert.ok(inPtr > 0, "gc_alloc must return non-null");
  try {
    new Uint8Array(memory.buffer).set(encoded, inPtr);
    const packed = fn(inPtr, encoded.length);
    assert.ok(packed !== 0n, "WASM export must return non-zero");
    const outPtr = Number(packed >> 32n);
    const outLen = Number(packed & 0xffffffffn);
    try {
      const outBytes = new Uint8Array(memory.buffer, outPtr, outLen);
      return JSON.parse(new TextDecoder("utf-8").decode(outBytes));
    } finally {
      gc_dealloc(outPtr, outLen);
    }
  } finally {
    gc_dealloc(inPtr, encoded.length);
  }
}

function analyze(payload) {
  return callWasm(gc_analyze_json, payload);
}

function analyzeClarityTone(payload) {
  return callWasm(gc_clarity_tone_json, payload);
}

function rewrite(payload) {
  return callWasm(gc_rewrite_json, payload);
}

const enDefault = analyze({
  text: "This are vry unique.",
  lang: "en-US",
  fast_only: true,
});
assert.equal(enDefault.ok, true);
assert.equal(enDefault.language_tag, "en-US");
assert.equal(enDefault.gector_quantized, false);
assert.equal(enDefault.model_profile, "deterministic");
assert.ok(
  enDefault.issues.some((i) => i.replacements?.[0] === "very" && i.source === "spelling"),
  "expected `vry` -> `very` from deterministic spelling source"
);

const en = analyze({
  text: "This are vry unique.",
  lang: "en-US",
  fast_only: true,
  model_profile: "gector-compact-int8",
});
assert.equal(en.ok, true);
assert.equal(en.language_tag, "en-US");
assert.equal(en.gector_quantized, true);
assert.equal(en.model_profile, "gector-compact-int8");
assert.ok(
  en.issues.some((i) => i.replacements?.[0] === "very" && i.source === "spelling"),
  "expected `vry` -> `very` from spelling source"
);

const ptDelta = analyze({
  text: "Como nós estamos aqui fazendo oque",
  lang: "auto",
  fast_only: true,
  offset: 10,
  char_offset: 8,
});
assert.equal(ptDelta.ok, true);
assert.equal(ptDelta.language_tag, "pt-BR");
assert.ok(ptDelta.issues[0].start >= 10 && ptDelta.issues[0].char_start >= 8);

const ptCasual = analyze({
  text: "Como nós estamos aqui fazendo oque",
  lang: "auto",
});
assert.equal(ptCasual.ok, true);
assert.equal(ptCasual.language_tag, "pt-BR");
assert.ok(
  ptCasual.issues.some((i) => i.replacements?.[0] === "o que"),
  "expected `oque` -> `o que`"
);

const pt = analyze({ text: "Ficou cada vez mas claro a anos.", lang: "auto" });
assert.equal(pt.ok, true);
assert.equal(pt.language_tag, "pt-BR");
assert.equal(pt.issues.length, 2, "expected 2 deduped PT-BR issues");

// Verify reverse-order UTF-8 byte replacement across multiple non-overlapping issues.
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8");
let ptText = "Ficou cada vez mas claro a anos.";
for (const issue of [...pt.issues].sort((a, b) => b.start - a.start)) {
  const bytes = encoder.encode(ptText);
  ptText =
    decoder.decode(bytes.slice(0, issue.start)) +
    issue.replacements[0] +
    decoder.decode(bytes.slice(issue.end));
}
assert.equal(ptText, "Ficou cada vez mais claro há anos.");

const ct = analyzeClarityTone({
  text: "Maybe the report was written by the team in order to make a decision. Please ship immediately, thanks!",
  lang: "en-US",
});
assert.equal(ct.ok, true);
assert.equal(ct.module, "clarity_tone");
assert.equal(ct.off_hot_path, true);
assert.ok(ct.issues.length > 0, "expected decoupled clarity issues");
assert.ok(ct.dominant_tones.length > 0, "expected decoupled tone signals");

const ptTypo = analyze({
  text: "Vamos revisar o proejto e o docuemnto hoje.",
  lang: "pt-BR",
  fast_only: true,
});
assert.equal(ptTypo.ok, true);
assert.ok(
  ptTypo.issues.some((i) => i.replacements?.[0] === "projeto"),
  "expected PT-BR SymSpell `proejto` -> `projeto`"
);
assert.ok(
  ptTypo.issues.some((i) => i.replacements?.[0] === "documento"),
  "expected PT-BR SymSpell `docuemnto` -> `documento`"
);

const ptRw = rewrite({
  text: "Tendo em vista que o prazo acabou, encerramos a etapa.",
  lang: "pt-BR",
});
assert.equal(ptRw.ok, true);
assert.ok(ptRw.proposals.length >= 1, "expected PT-BR rewrite proposal");
assert.ok(
  ptRw.proposals[0].rewritten.includes("Porque"),
  `expected concise rewrite starting with Porque, got: ${ptRw.proposals[0].rewritten}`
);

console.log(
  `WASM smoke test passed: EN (${en.issues.length} issues), PT-BR (${pt.issues.length} issues -> "${ptText}"), PT-BR SymSpell (${ptTypo.issues.length} typos), Rewrite (${ptRw.proposals.length} proposals -> "${ptRw.proposals[0].rewritten}"), Clarity/Tone (${ct.issues.length} issues, tones=${ct.dominant_tones.join(",")}).`
);
