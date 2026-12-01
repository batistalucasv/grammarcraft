import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const dir = path.dirname(fileURLToPath(import.meta.url));
const wasmPath = path.join(dir, "dist", "grammarcraft_wasm.wasm");
const bytes = fs.readFileSync(wasmPath);
const { instance } = await WebAssembly.instantiate(bytes, {});
const { memory, gc_alloc, gc_dealloc, gc_analyze_json } = instance.exports;

function analyze(payload) {
  const encoded = new TextEncoder().encode(JSON.stringify(payload));
  const inPtr = gc_alloc(encoded.length);
  assert.ok(inPtr > 0, "gc_alloc must return non-null");
  try {
    new Uint8Array(memory.buffer).set(encoded, inPtr);
    const packed = gc_analyze_json(inPtr, encoded.length);
    assert.ok(packed !== 0n, "gc_analyze_json must return non-zero");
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

const en = analyze({ text: "This are very unique.", lang: "en-US" });
assert.equal(en.ok, true);
assert.equal(en.language_tag, "en-US");
assert.ok(Array.isArray(en.issues) && en.issues.length > 0, "expected EN issues");

const pt = analyze({ text: "Ficou cada vez mas claro a anos.", lang: "pt-BR" });
assert.equal(pt.ok, true);
assert.equal(pt.issues.length, 2, "expected 2 deduped PT-BR issues");

console.log(
  `WASM smoke test passed: EN (${en.issues.length} issues), PT-BR (${pt.issues.length} issues).`
);
