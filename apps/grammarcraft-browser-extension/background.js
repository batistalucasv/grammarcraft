"use strict";

const NATIVE_HOST_NAME = "ai.storyteller.grammarcraft";
const WASM_ASSET_PATH = "grammarcraft_wasm.wasm";

const DEFAULT_SETTINGS = {
  engineMode: "wasm",
  daemonUrl: "http://127.0.0.1:47891",
  daemonToken: "",
  modelProfile: "deterministic",
  lang: "auto",
  audience: "general",
  formality: "neutral",
  translateTarget: "off",
  clarityToneOptIn: false,
  disabledHosts: [],
  personalDictionary: [],
};

const DAEMON_TIMEOUT_MS = 5000;
const MAX_PERSONAL_DICTIONARY_WORDS = 2000;

let wasmExportsPromise = null;
let lastReport = null;

function getApi() {
  return typeof browser !== "undefined" ? browser : chrome;
}

// Shared helpers live in lib/text_utils.js: MV2 loads it before this script via
// `background.scripts`; the MV3 service worker pulls it in with importScripts.
if (
  typeof importScripts === "function" &&
  (typeof globalThis === "undefined" || !globalThis.GrammarCraftTextUtils)
) {
  importScripts("lib/text_utils.js");
}
const { normalizeDictionaryWord } = globalThis.GrammarCraftTextUtils;

function normalizePersonalDictionary(list) {
  if (!Array.isArray(list)) {
    return [];
  }
  const seen = new Set();
  const out = [];
  for (const item of list) {
    const word = normalizeDictionaryWord(item);
    if (!word || seen.has(word)) {
      continue;
    }
    seen.add(word);
    out.push(word);
    if (out.length >= MAX_PERSONAL_DICTIONARY_WORDS) {
      break;
    }
  }
  return out;
}

async function getSettings() {
  const api = getApi();
  const stored = await api.storage.local.get(DEFAULT_SETTINGS);
  const merged = { ...DEFAULT_SETTINGS, ...stored };
  merged.personalDictionary = normalizePersonalDictionary(merged.personalDictionary);
  return merged;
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

function normalizeLoopbackDaemonUrl(rawUrl) {
  const candidate = String(rawUrl || DEFAULT_SETTINGS.daemonUrl).trim();
  if (!candidate) {
    return DEFAULT_SETTINGS.daemonUrl;
  }
  let parsed;
  try {
    parsed = new URL(candidate);
  } catch {
    throw new Error("Invalid daemon URL. Use http://127.0.0.1:<port> or http://localhost:<port>.");
  }
  if (parsed.protocol !== "http:") {
    throw new Error("Daemon URL must use http:// on loopback (127.0.0.1 or localhost).");
  }
  if (parsed.username || parsed.password) {
    throw new Error("Daemon URL must not include embedded credentials.");
  }
  const host = parsed.hostname.toLowerCase();
  if (host !== "127.0.0.1" && host !== "localhost" && host !== "[::1]") {
    throw new Error(
      `Remote host "${host}" is blocked for privacy. Only 127.0.0.1, localhost or [::1] is allowed.`
    );
  }
  return parsed.origin;
}

function mapDaemonIssue(issue) {
  const start =
    typeof issue.start === "number"
      ? issue.start
      : issue.span
        ? issue.span.start
        : 0;
  const end =
    typeof issue.end === "number"
      ? issue.end
      : issue.span
        ? issue.span.end
        : 0;
  return {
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
    start,
    end,
    char_start: issue.char_start,
    char_end: issue.char_end,
    title: issue.title,
    explanation: issue.explanation,
    replacements: (issue.replacements || [])
      .map((r) => (typeof r === "string" ? r : r && r.text))
      .filter((t) => typeof t === "string"),
  };
}

async function daemonFetchJson(path, { method = "GET", body } = {}, settings = {}) {
  const baseUrl = normalizeLoopbackDaemonUrl(settings.daemonUrl);
  const token = String(settings.daemonToken || "").trim();
  if (!token) {
    throw new Error("Daemon Bearer token is required.");
  }
  const headers = {
    Authorization: `Bearer ${token}`,
  };
  const init = { method, headers };
  if (body !== undefined) {
    headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(body);
  }
  const controller = typeof AbortController !== "undefined" ? new AbortController() : null;
  let timer = null;
  if (controller) {
    init.signal = controller.signal;
    timer = setTimeout(() => controller.abort(), DAEMON_TIMEOUT_MS);
  }
  let response;
  try {
    response = await fetch(`${baseUrl}${path}`, init);
  } catch (err) {
    if (err && err.name === "AbortError") {
      throw new Error(`Daemon request timed out after ${DAEMON_TIMEOUT_MS}ms.`);
    }
    throw new Error(`Unable to reach local daemon at ${baseUrl}.`);
  } finally {
    if (timer !== null) {
      clearTimeout(timer);
    }
  }
  let data = null;
  try {
    data = await response.json();
  } catch {
    // Non-JSON response handled below.
  }
  if (!response.ok) {
    const detail = (data && data.error) || `HTTP ${response.status}`;
    throw new Error(`Daemon rejected request (${detail}).`);
  }
  if (!data || !data.ok) {
    throw new Error((data && data.error) || "Daemon returned an error.");
  }
  return data.result !== undefined && data.result !== null ? data.result : data;
}

function utf8ByteSlice(text, byteStart, byteEnd) {
  const encoder = new TextEncoder();
  const decoder = new TextDecoder("utf-8");
  const bytes = encoder.encode(text);
  const s = Math.max(0, Math.min(bytes.length, byteStart));
  const e = Math.max(s, Math.min(bytes.length, byteEnd));
  return decoder.decode(bytes.slice(s, e));
}

function extractIssueSnippet(text, issue, byteOffset = 0) {
  if (typeof text !== "string" || !text.length || !issue) {
    return "";
  }
  if (
    typeof issue.start === "number" &&
    typeof issue.end === "number" &&
    issue.end > issue.start
  ) {
    const localStart = issue.start - byteOffset;
    const localEnd = issue.end - byteOffset;
    if (localStart >= 0 && localEnd > localStart) {
      return utf8ByteSlice(text, localStart, localEnd);
    }
  }
  return "";
}

function filterIssuesByPersonalDictionary(
  issues,
  text,
  personalDictionary,
  byteOffset = 0
) {
  if (!Array.isArray(issues) || issues.length === 0) {
    return [];
  }
  const normalized = normalizePersonalDictionary(personalDictionary);
  if (normalized.length === 0) {
    return issues;
  }
  const dictSet = new Set(normalized);
  return issues.filter((issue) => {
    const snippet = normalizeDictionaryWord(
      extractIssueSnippet(text, issue, byteOffset)
    );
    if (!snippet) {
      return true;
    }
    return !dictSet.has(snippet);
  });
}

function normalizeRewriteProposal(proposal) {
  if (!proposal || typeof proposal !== "object") {
    return null;
  }
  const original = typeof proposal.original === "string" ? proposal.original : "";
  const rewritten = typeof proposal.rewritten === "string" ? proposal.rewritten : "";
  if (!rewritten) {
    return null;
  }
  const savings =
    typeof proposal.savings_chars === "number"
      ? proposal.savings_chars
      : Math.max(0, original.length - rewritten.length);
  return {
    original,
    rewritten,
    reason: typeof proposal.reason === "string" ? proposal.reason : "",
    savings_chars: savings,
    start: typeof proposal.start === "number" ? proposal.start : undefined,
    end: typeof proposal.end === "number" ? proposal.end : undefined,
    char_start: typeof proposal.char_start === "number" ? proposal.char_start : undefined,
    char_end: typeof proposal.char_end === "number" ? proposal.char_end : undefined,
  };
}

function extractProposalsList(raw) {
  if (!raw || typeof raw !== "object") {
    return [];
  }
  const list = Array.isArray(raw.proposals)
    ? raw.proposals
    : raw.result && Array.isArray(raw.result.proposals)
      ? raw.result.proposals
      : [];
  return list.map(normalizeRewriteProposal).filter(Boolean);
}

async function rewriteWithDaemon(payload, settings) {
  const raw = await daemonFetchJson(
    "/v1/rewrite",
    {
      method: "POST",
      body: {
        text: payload.text,
        lang: payload.lang || "auto",
      },
    },
    settings
  );
  return {
    ok: true,
    engine: "daemon",
    daemonFallback: false,
    language:
      raw.language || (raw.result && raw.result.language) || payload.lang || "auto",
    proposals: extractProposalsList(raw),
  };
}

async function rewriteWithWasm(payload) {
  const exports = await loadWasmExports();
  if (typeof exports.gc_rewrite_json !== "function") {
    return {
      ok: true,
      engine: "wasm",
      unavailable: true,
      language: payload.lang || "auto",
      proposals: [],
    };
  }
  const raw = await analyzeWithWasm(
    {
      text: payload.text,
      lang: payload.lang || "auto",
    },
    "gc_rewrite_json"
  );
  return {
    ok: true,
    engine: "wasm",
    language: (raw && raw.language) || payload.lang || "auto",
    proposals: extractProposalsList(raw),
  };
}

async function rewriteWithNative(payload) {
  const reply = await sendNativeCommand("review.rewrite", {
    text: payload.text,
    lang: payload.lang || "auto",
  });
  if (!reply || !reply.ok) {
    throw new Error((reply && reply.error) || "Native review.rewrite failed");
  }
  const result = reply.result || reply;
  return {
    ok: true,
    engine: "native",
    language: (result && result.language) || payload.lang || "auto",
    proposals: extractProposalsList(result),
  };
}

async function analyzeWithDaemon(payload, settings) {
  const result = await daemonFetchJson(
    "/v1/check",
    {
      method: "POST",
      body: {
        text: payload.text,
        lang: payload.lang || "auto",
        fast_only: payload.fast_only !== false,
        offset: Number(payload.offset) || 0,
        char_offset: Number(payload.char_offset) || 0,
      },
    },
    settings
  );
  return {
    ok: true,
    engine: "daemon",
    daemonFallback: false,
    language_tag: result.language || result.language_tag || payload.lang || "en-US",
    score:
      result.score && typeof result.score === "object"
        ? result.score.score
        : result.score,
    word_count: result.stats && result.stats.words,
    flesch_reading_ease:
      result.readability && result.readability.flesch_reading_ease,
    gector_quantized: Boolean(result.gector_quantized),
    latency_ms: result.latency_ms,
    issues: (result.issues || []).map(mapDaemonIssue),
  };
}

async function analyzeClarityToneWithDaemon(payload, settings) {
  const result = await daemonFetchJson(
    "/v1/clarity-tone",
    {
      method: "POST",
      body: payload,
    },
    settings
  );
  return {
    ok: true,
    engine: "daemon",
    daemonFallback: false,
    ...result,
    issues: (result.issues || []).map(mapDaemonIssue),
  };
}

async function analyzeWithNative(payload) {
  await sendNativeCommand("ai.selectModel", {
    profile: payload.model_profile || "deterministic",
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

// Messages that change configuration or exfiltrate it may only come from the
// extension's own pages (popup); web-page content scripts must not send them.
const EXTENSION_PAGE_ONLY_MESSAGES = new Set([
  "updateSettings",
  "clearDictionary",
  "checkDaemonHealth",
]);

function isTrustedSender(sender) {
  return Boolean(sender) && sender.id === getApi().runtime.id;
}

function isExtensionPageSender(sender) {
  if (!isTrustedSender(sender)) {
    return false;
  }
  if (typeof sender.url === "string" && sender.url) {
    return sender.url.startsWith(getApi().runtime.getURL(""));
  }
  return !sender.tab;
}

function redactSettings(settings) {
  const { daemonToken, ...rest } = settings;
  return { ...rest, daemonToken: "", daemonTokenSet: Boolean(daemonToken) };
}

let dictionaryWrites = Promise.resolve();

// One read-modify-write of the word list at a time, so two tabs cannot undo each other.
function withDictionary(task) {
  const run = dictionaryWrites.then(task);
  dictionaryWrites = run.catch(() => {});
  return run;
}

async function handleMessage(message, sender) {
  if (!isTrustedSender(sender)) {
    return { ok: false, error: "Untrusted message sender" };
  }
  const settings = await getSettings();
  const msgType = (message && (message.type || message.action)) || "";
  const fromExtensionPage = isExtensionPageSender(sender);
  if (EXTENSION_PAGE_ONLY_MESSAGES.has(msgType) && !fromExtensionPage) {
    return { ok: false, error: "Message not allowed from content scripts" };
  }
  if (msgType === "analyze") {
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
      model_profile: message.model_profile || settings.modelProfile || "deterministic",
      offset: Number(message.offset) || 0,
      char_offset: Number(message.char_offset) || 0,
      personal_dictionary: settings.personalDictionary || [],
    };
    let report;
    if (settings.engineMode === "native") {
      report = await analyzeWithNative(payload);
    } else if (settings.engineMode === "daemon") {
      try {
        report = await analyzeWithDaemon(payload, settings);
      } catch (err) {
        report = await analyzeWithWasm(payload);
        report.engine = "wasm";
        report.daemonFallback = true;
        report.daemonError = err instanceof Error ? err.message : String(err);
      }
    } else {
      report = await analyzeWithWasm(payload);
      report.engine = "wasm";
    }
    if (report && Array.isArray(report.issues)) {
      report.issues = filterIssuesByPersonalDictionary(
        report.issues,
        payload.text,
        settings.personalDictionary,
        payload.offset
      );
    }
    report.translateTarget = settings.translateTarget;
    report.clarityToneOptIn = Boolean(settings.clarityToneOptIn);
    report.disabledHosts = disabled;
    lastReport = report;
    return report;
  }
  if (msgType === "rewrite") {
    const payload = {
      text: String(message.text || ""),
      lang: message.lang || settings.lang || "auto",
    };
    if (payload.text.trim().length < 2) {
      return { ok: true, language: payload.lang, proposals: [] };
    }
    if (settings.engineMode === "native") {
      try {
        return await rewriteWithNative(payload);
      } catch (err) {
        const fallback = await rewriteWithWasm(payload);
        fallback.nativeFallback = true;
        fallback.nativeError = err instanceof Error ? err.message : String(err);
        return fallback;
      }
    }
    if (settings.engineMode === "daemon") {
      try {
        return await rewriteWithDaemon(payload, settings);
      } catch (err) {
        const fallback = await rewriteWithWasm(payload);
        fallback.daemonFallback = true;
        fallback.daemonError = err instanceof Error ? err.message : String(err);
        return fallback;
      }
    }
    return rewriteWithWasm(payload);
  }
  if (msgType === "addDictionaryWord") {
    const word = normalizeDictionaryWord(message.word);
    if (!word) {
      return { ok: false, error: "Empty dictionary word" };
    }
    const nextDict = await withDictionary(async () => {
      const current = (await getSettings()).personalDictionary;
      if (current.includes(word)) {
        return current;
      }
      if (current.length >= MAX_PERSONAL_DICTIONARY_WORDS) {
        return null;
      }
      const next = [...current, word];
      await api.storage.local.set({ personalDictionary: next });
      return next;
    });
    if (!nextDict) {
      return { ok: false, full: true, error: "Personal dictionary is full" };
    }

    if (settings.engineMode === "daemon" && String(settings.daemonToken || "").trim()) {
      daemonFetchJson(
        "/v1/dict/add",
        { method: "POST", body: { word } },
        settings
      ).catch(() => {});
    } else if (settings.engineMode === "native") {
      sendNativeCommand("dict.add", { word }).catch(() => {});
    }
    return {
      ok: true,
      word,
      count: nextDict.length,
      personalDictionary: nextDict,
    };
  }
  if (msgType === "clearDictionary") {
    await withDictionary(() => api.storage.local.set({ personalDictionary: [] }));
    return { ok: true, count: 0, personalDictionary: [] };
  }
  if (msgType === "analyzeClarityTone") {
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
    if (settings.engineMode === "daemon") {
      try {
        return await analyzeClarityToneWithDaemon(payload, settings);
      } catch (err) {
        const ctFallback = await analyzeWithWasm(payload, "gc_clarity_tone_json");
        ctFallback.engine = "wasm";
        ctFallback.daemonFallback = true;
        ctFallback.daemonError = err instanceof Error ? err.message : String(err);
        return ctFallback;
      }
    }
    const ctReport = await analyzeWithWasm(payload, "gc_clarity_tone_json");
    ctReport.engine = "wasm";
    return ctReport;
  }
  if (msgType === "checkDaemonHealth") {
    try {
      const effective = {
        daemonUrl:
          typeof message.daemonUrl === "string"
            ? message.daemonUrl
            : settings.daemonUrl,
        daemonToken:
          typeof message.daemonToken === "string"
            ? message.daemonToken
            : settings.daemonToken,
      };
      const result = await daemonFetchJson("/v1/health", { method: "GET" }, effective);
      return {
        ok: true,
        onnx_specialists: Array.isArray(result.onnx_specialists)
          ? result.onnx_specialists
          : [],
        version: result.version || "",
        model_profile: result.model_profile || "",
      };
    } catch (err) {
      return {
        ok: false,
        error: err instanceof Error ? err.message : String(err),
      };
    }
  }
  if (msgType === "translate") {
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
  if (msgType === "getStatus") {
    return {
      ok: true,
      settings: fromExtensionPage ? settings : redactSettings(settings),
      lastReport,
    };
  }
  if (msgType === "updateSettings") {
    const patch = { ...(message.settings || {}) };
    if (typeof patch.daemonUrl === "string") {
      try {
        patch.daemonUrl = normalizeLoopbackDaemonUrl(patch.daemonUrl);
      } catch (err) {
        return {
          ok: false,
          error: err instanceof Error ? err.message : String(err),
        };
      }
    }
    if (typeof patch.daemonToken === "string") {
      patch.daemonToken = patch.daemonToken.trim();
    }
    if (Array.isArray(patch.personalDictionary)) {
      patch.personalDictionary = normalizePersonalDictionary(patch.personalDictionary);
    }
    const next = { ...settings, ...patch };
    await api.storage.local.set(patch);
    return { ok: true, settings: next };
  }
  if (msgType === "toggleHostDisabled") {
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
    await api.storage.local.set({ disabledHosts: next.disabledHosts });
    return {
      ok: true,
      disabled: disabled.has(host),
      settings: fromExtensionPage ? next : redactSettings(next),
    };
  }
  return { ok: false, error: "Unknown message type" };
}

const api = getApi();
const isFirefoxRuntime = typeof browser !== "undefined";
api.runtime.onMessage.addListener((message, sender, sendResponse) => {
  const promise = handleMessage(message, sender).catch((err) => ({
    ok: false,
    error: err instanceof Error ? err.message : String(err),
  }));
  if (isFirefoxRuntime) {
    return promise;
  }
  promise.then(sendResponse);
  return true;
});
