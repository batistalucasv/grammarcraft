"use strict";

const NATIVE_HOST_NAME = "ai.storyteller.grammarcraft";
const WASM_ASSET_PATH = "grammarcraft_wasm.wasm";

const DEFAULT_SETTINGS = {
  engineMode: "wasm",
  lang: "auto",
  audience: "general",
  formality: "neutral",
  translateTarget: "off",
  autoFix: false,
};

let wasmExportsPromise = null;
let lastReport = null;

function getApi() {
  return typeof browser !== "undefined" ? browser : chrome;
}

async function getSettings() {
  const api = getApi();
  const stored = await api.storage.local.get(DEFAULT_SETTINGS);
  return { ...DEFAULT_SETTINGS, ...stored };
}

async function loadWasmExports() {
  if (wasmExportsPromise) {
    return wasmExportsPromise;
  }
  wasmExportsPromise = (async () => {
    const api = getApi();
    const url = api.runtime.getURL(WASM_ASSET_PATH);
    const response = await fetch(url);
    if (!response.ok) {
      throw new Error(
        `Missing ${WASM_ASSET_PATH} (HTTP ${response.status}). Run apps/grammarcraft-browser-extension/build.sh first.`
      );
    }
    const bytes = await response.arrayBuffer();
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return instance.exports;
  })().catch((err) => {
    wasmExportsPromise = null;
    throw err;
  });
  return wasmExportsPromise;
}

async function analyzeWithWasm(payload) {
  const exports = await loadWasmExports();
  const encoder = new TextEncoder();
  const decoder = new TextDecoder("utf-8");
  const encoded = encoder.encode(JSON.stringify(payload));
  const inPtr = exports.gc_alloc(encoded.length);
  if (!inPtr) {
    throw new Error("WASM gc_alloc returned null");
  }
  try {
    const mem = new Uint8Array(exports.memory.buffer);
    mem.set(encoded, inPtr);
    const packed = exports.gc_analyze_json(inPtr, encoded.length);
    if (packed === 0n) {
      throw new Error("WASM gc_analyze_json returned null");
    }
    const outPtr = Number(packed >> 32n);
    const outLen = Number(packed & 0xffffffffn);
    try {
      const outBytes = new Uint8Array(exports.memory.buffer, outPtr, outLen);
      return JSON.parse(decoder.decode(outBytes));
    } finally {
      exports.gc_dealloc(outPtr, outLen);
    }
  } finally {
    exports.gc_dealloc(inPtr, encoded.length);
  }
}

function sendNativeCommand(command, params = {}) {
  const api = getApi();
  return new Promise((resolve, reject) => {
    try {
      api.runtime.sendNativeMessage(
        NATIVE_HOST_NAME,
        { id: Date.now(), command, params },
        (reply) => {
          const err = api.runtime.lastError;
          if (err) {
            reject(new Error(err.message));
            return;
          }
          resolve(reply);
        }
      );
    } catch (err) {
      reject(err);
    }
  });
}

async function analyzeWithNative(payload) {
  await sendNativeCommand("doc.set_text", { text: payload.text });
  await sendNativeCommand("goals.set", {
    audience: payload.audience || "general",
    formality: payload.formality || "neutral",
  });
  const checkReply = await sendNativeCommand("review.check", {
    lang: payload.lang || null,
  });
  if (!checkReply || !checkReply.ok) {
    throw new Error((checkReply && checkReply.error) || "Native review.check failed");
  }
  const result = checkReply.result || {};
  return {
    ok: true,
    engine: "native",
    language_tag: result.language_tag || payload.lang || "en-US",
    score: result.score && result.score.score,
    word_count: result.stats && result.stats.words,
    flesch_reading_ease:
      result.readability && result.readability.flesch_reading_ease,
    issues: (result.issues || []).map((issue) => ({
      rule_id: issue.rule_id,
      category: issue.category,
      severity: issue.severity,
      start: issue.span ? issue.span.start : 0,
      end: issue.span ? issue.span.end : 0,
      title: issue.title,
      explanation: issue.explanation,
      replacements: (issue.replacements || []).map((r) => r.text),
    })),
  };
}

async function translateWithNative(text, targetLang) {
  await sendNativeCommand("translate.configure", {
    enabled: true,
    target_lang: targetLang,
    allow_remote: false,
  });
  const reply = await sendNativeCommand("translate.live", {
    text,
    target_lang: targetLang,
    apply: false,
  });
  if (!reply || !reply.ok) {
    throw new Error((reply && reply.error) || "Native translate.live failed");
  }
  const result = reply.result || {};
  return {
    ok: true,
    translated_text: result.translated_text || "",
    source_lang: result.source_lang || "",
    target_lang: result.target_lang || targetLang,
  };
}

const api = getApi();
api.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  (async () => {
    const settings = await getSettings();
    if (message.type === "analyze") {
      const payload = {
        text: message.text || "",
        lang: message.lang || settings.lang,
        audience: settings.audience,
        formality: settings.formality,
      };
      let report;
      if (settings.engineMode === "native") {
        report = await analyzeWithNative(payload);
      } else {
        report = await analyzeWithWasm(payload);
        report.engine = "wasm";
      }
      report.translateTarget = settings.translateTarget;
      report.autoFix = Boolean(settings.autoFix);
      lastReport = report;
      sendResponse(report);
      return;
    }
    if (message.type === "translate") {
      if (settings.engineMode !== "native") {
        sendResponse({
          ok: false,
          error: "Live translation requires Desktop Native Messaging mode.",
        });
        return;
      }
      const reply = await translateWithNative(
        message.text || "",
        message.targetLang || settings.translateTarget
      );
      sendResponse(reply);
      return;
    }
    if (message.type === "getStatus") {
      sendResponse({ ok: true, settings, lastReport });
      return;
    }
    if (message.type === "updateSettings") {
      const next = { ...settings, ...(message.settings || {}) };
      await api.storage.local.set(next);
      sendResponse({ ok: true, settings: next });
      return;
    }
    sendResponse({ ok: false, error: "Unknown message type" });
  })().catch((err) => {
    sendResponse({ ok: false, error: err instanceof Error ? err.message : String(err) });
  });
  return true;
});
