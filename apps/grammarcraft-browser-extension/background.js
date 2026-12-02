"use strict";

const NATIVE_HOST_NAME = "ai.storyteller.grammarcraft";
const WASM_ASSET_PATH = "grammarcraft_wasm.wasm";

const DEFAULT_SETTINGS = {
  engineMode: "wasm",
  modelProfile: "gector-compact-int8",
  lang: "auto",
  audience: "general",
  formality: "neutral",
  translateTarget: "off",
  autoFix: false,
  clarityToneOptIn: false,
  disabledHosts: [],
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

async function analyzeWithWasm(payload, exportName = "gc_analyze_json") {
  const exports = await loadWasmExports();
  const fnRef = exports[exportName];
  if (typeof fnRef !== "function") {
    throw new Error(`WASM export ${exportName} is unavailable`);
  }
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
    const packed = fnRef(inPtr, encoded.length);
    if (packed === 0n) {
      throw new Error(`WASM ${exportName} returned null`);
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
  await sendNativeCommand("ai.selectModel", {
    profile: payload.model_profile || "gector-compact-int8",
  });
  await sendNativeCommand("doc.set_text", { text: payload.text });
  await sendNativeCommand("goals.set", {
    audience: payload.audience || "general",
    formality: payload.formality || "neutral",
  });
  const checkReply = await sendNativeCommand("review.check", {
    language: payload.lang || "auto",
    fast_only: payload.fast_only !== false,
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
      source:
        issue.source ||
        (issue.rule_id === "model.gector.onnx" || issue.rule_id === "model.gector"
          ? "model"
          : issue.rule_id === "proof.spelling"
            ? "spelling"
            : "rule"),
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

async function handleMessage(message) {
  const settings = await getSettings();
  if (message.type === "analyze") {
    const disabled = Array.isArray(settings.disabledHosts) ? settings.disabledHosts : [];
    if (message.host && disabled.includes(message.host)) {
      return { ok: true, disabled: true, issues: [], disabledHosts: disabled };
    }
    const payload = {
      text: message.text || "",
      lang: message.lang || settings.lang,
      audience: settings.audience,
      formality: settings.formality,
      fast_only: message.fast_only !== false,
      model_profile: message.model_profile || settings.modelProfile || "gector-compact-int8",
      offset: Number(message.offset) || 0,
      char_offset: Number(message.char_offset) || 0,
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
    report.clarityToneOptIn = Boolean(settings.clarityToneOptIn);
    report.disabledHosts = disabled;
    lastReport = report;
    return report;
  }
  if (message.type === "analyzeClarityTone") {
    if (!settings.clarityToneOptIn && !message.force) {
      return {
        ok: true,
        module: "clarity_tone",
        off_hot_path: true,
        disabled: true,
        issues: [],
        dominant_tones: [],
      };
    }
    const payload = {
      text: message.text || "",
      lang: message.lang || settings.lang,
      audience: settings.audience,
      formality: settings.formality,
      include_clarity: message.include_clarity !== false,
      include_tone: message.include_tone !== false,
      offset: Number(message.offset) || 0,
      char_offset: Number(message.char_offset) || 0,
    };
    if (settings.engineMode === "native") {
      const reply = await sendNativeCommand("review.clarity_tone", payload);
      if (!reply || !reply.ok) {
        throw new Error((reply && reply.error) || "Native review.clarity_tone failed");
      }
      return { ok: true, engine: "native", ...(reply.result || {}) };
    }
    const ctReport = await analyzeWithWasm(payload, "gc_clarity_tone_json");
    ctReport.engine = "wasm";
    return ctReport;
  }
  if (message.type === "translate") {
    if (settings.engineMode !== "native") {
      return {
        ok: false,
        error: "Live translation requires Desktop Native Messaging mode.",
      };
    }
    return translateWithNative(
      message.text || "",
      message.targetLang || settings.translateTarget
    );
  }
  if (message.type === "getStatus") {
    return { ok: true, settings, lastReport };
  }
  if (message.type === "updateSettings") {
    const next = { ...settings, ...(message.settings || {}) };
    await api.storage.local.set(next);
    return { ok: true, settings: next };
  }
  if (message.type === "toggleHostDisabled") {
    const host = String(message.host || "").trim();
    if (!host) {
      return { ok: false, error: "Missing host" };
    }
    const disabled = new Set(Array.isArray(settings.disabledHosts) ? settings.disabledHosts : []);
    if (disabled.has(host)) {
      disabled.delete(host);
    } else {
      disabled.add(host);
    }
    const next = { ...settings, disabledHosts: [...disabled] };
    await api.storage.local.set(next);
    return { ok: true, disabled: disabled.has(host), settings: next };
  }
  return { ok: false, error: "Unknown message type" };
}

const api = getApi();
const isFirefoxRuntime = typeof browser !== "undefined";
api.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  const promise = handleMessage(message).catch((err) => ({
    ok: false,
    error: err instanceof Error ? err.message : String(err),
  }));
  if (isFirefoxRuntime) {
    return promise;
  }
  promise.then(sendResponse);
  return true;
});
