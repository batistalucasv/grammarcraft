import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { fileURLToPath } from "node:url";

import textUtils from "./lib/text_utils.js";

const EXT_DIR = path.dirname(fileURLToPath(import.meta.url));
const BACKGROUND_SRC = fs.readFileSync(path.join(EXT_DIR, "background.js"), "utf8");
const CONTENT_SRC = fs.readFileSync(path.join(EXT_DIR, "content.js"), "utf8");
const TEXT_UTILS_SRC = fs.readFileSync(path.join(EXT_DIR, "lib", "text_utils.js"), "utf8");

const POPUP_SENDER = { id: "test-id", url: "moz-extension://test-id/popup.html" };
const CONTENT_SENDER = {
  id: "test-id",
  url: "https://example.com/page",
  tab: { id: 7, url: "https://example.com/page" },
};
const FOREIGN_SENDER = { id: "other-extension", url: "moz-extension://other/popup.html" };

function readJson(relPath) {
  const abs = path.join(EXT_DIR, relPath);
  return JSON.parse(fs.readFileSync(abs, "utf8"));
}

function assertFilesExist(relPaths, label) {
  for (const rel of relPaths) {
    const abs = path.join(EXT_DIR, rel);
    assert.ok(fs.existsSync(abs), `${label}: referenced file must exist on disk: ${rel}`);
  }
}

/**
 * Creates an isolated VM harness for `background.js` with mocked WebExtension APIs,
 * `fetch`, `WebAssembly.instantiate`, and native messaging.
 */
function createBackgroundHarness(options = {}) {
  const storageState = { ...(options.storage || {}) };
  const wasmCalls = [];
  const fetchCalls = [];
  const nativeCalls = [];
  let messageListener = null;

  const encoder = new TextEncoder();
  const decoder = new TextDecoder("utf-8");

  function buildMockWasmExports() {
    const buffer = new ArrayBuffer(256 * 1024);
    const view = new Uint8Array(buffer);
    let bump = 1024;

    const alloc = (len) => {
      const ptr = bump;
      bump += len + 16;
      return ptr;
    };

    const makeJsonExport = (name, handler) => (inPtr, inLen) => {
      const reqStr = decoder.decode(view.slice(inPtr, inPtr + inLen));
      const req = JSON.parse(reqStr);
      wasmCalls.push({ exportName: name, payload: req });
      const resObj = handler
        ? handler(req)
        : name === "gc_rewrite_json"
          ? { ok: true, language: req.lang || "pt-BR", proposals: [] }
          : {
              ok: true,
              language_tag: req.lang || "pt-BR",
              score: 96,
              word_count: 5,
              flesch_reading_ease: 72.5,
              model_profile: "gector-compact-int8",
              gector_quantized: true,
              issues: [],
            };
      const outBytes = encoder.encode(JSON.stringify(resObj));
      const outPtr = alloc(outBytes.length);
      view.set(outBytes, outPtr);
      return (BigInt(outPtr) << 32n) | BigInt(outBytes.length);
    };

    return {
      memory: { buffer },
      gc_alloc: alloc,
      gc_dealloc: () => {},
      gc_analyze_json: makeJsonExport("gc_analyze_json", options.onWasmAnalyze),
      gc_clarity_tone_json: makeJsonExport("gc_clarity_tone_json", options.onWasmClarityTone),
      gc_rewrite_json: makeJsonExport("gc_rewrite_json", options.onWasmRewrite),
    };
  }

  const mockWasmExports = options.wasmExports || buildMockWasmExports();

  const mockBrowser = {
    storage: {
      local: {
        async get(defaults) {
          return { ...defaults, ...storageState };
        },
        async set(next) {
          Object.assign(storageState, next);
        },
      },
    },
    runtime: {
      id: "test-id",
      lastError: null,
      getURL(assetPath) {
        return `moz-extension://test-id/${assetPath}`;
      },
      onMessage: {
        addListener(fn) {
          messageListener = fn;
        },
      },
      sendNativeMessage(host, msg, cb) {
        nativeCalls.push({ host, msg });
        if (options.onNativeMessage) {
          try {
            const reply = options.onNativeMessage(msg, host);
            mockBrowser.runtime.lastError = null;
            cb(reply);
          } catch (err) {
            mockBrowser.runtime.lastError = { message: err.message };
            cb(undefined);
            mockBrowser.runtime.lastError = null;
          }
          return;
        }
        mockBrowser.runtime.lastError = null;
        cb({ ok: true, result: {} });
      },
    },
  };

  const mockFetch = async (url, init = {}) => {
    fetchCalls.push({ url: String(url), init });
    if (String(url).startsWith("moz-extension://")) {
      return {
        ok: true,
        status: 200,
        async arrayBuffer() {
          return new ArrayBuffer(8);
        },
      };
    }
    if (options.onFetch) {
      return options.onFetch(String(url), init);
    }
    throw new Error(`Unexpected fetch to ${url}`);
  };

  const sandbox = {
    browser: mockBrowser,
    fetch: mockFetch,
    WebAssembly: {
      async instantiate() {
        return { instance: { exports: mockWasmExports } };
      },
    },
    TextEncoder,
    TextDecoder,
    URL,
    AbortController,
    Set,
    Map,
    BigInt,
    Uint8Array,
    setTimeout,
    clearTimeout,
    console,
  };
  sandbox.globalThis = sandbox;

  const ctx = vm.createContext(sandbox);
  vm.runInContext(TEXT_UTILS_SRC, ctx, { filename: "lib/text_utils.js" });
  vm.runInContext(BACKGROUND_SRC, ctx, { filename: "background.js" });
  assert.equal(typeof messageListener, "function", "background.js must register onMessage listener");

  return {
    // Defaults to the popup (extension page); pass a sender to simulate others.
    async send(message, sender = POPUP_SENDER) {
      const reply = await messageListener(message, sender, () => {});
      return reply === undefined ? reply : JSON.parse(JSON.stringify(reply));
    },
    storageState,
    wasmCalls,
    fetchCalls,
    nativeCalls,
  };
}

// ---------------------------------------------------------------------------
// 1. Manifest structural validity & referenced files on disk
// ---------------------------------------------------------------------------

test("manifest.json (Firefox MV2) is structurally valid and all referenced source files exist", () => {
  const mv2 = readJson("manifest.json");
  assert.equal(mv2.manifest_version, 2);
  assert.equal(typeof mv2.name, "string");
  assert.equal(typeof mv2.version, "string");
  assert.ok(Array.isArray(mv2.permissions) && mv2.permissions.includes("storage"));
  assert.ok(Array.isArray(mv2.background?.scripts));
  assert.deepEqual(mv2.background.scripts, ["lib/text_utils.js", "background.js"]);
  assert.equal(mv2.browser_action?.default_popup, "popup.html");
  assert.ok(Array.isArray(mv2.content_scripts) && mv2.content_scripts.length >= 1);
  assert.deepEqual(mv2.content_scripts[0].js, ["lib/text_utils.js", "content.js"]);
  assert.deepEqual(mv2.content_scripts[0].css, ["content.css"]);
  assert.equal(
    mv2.web_accessible_resources,
    undefined,
    "WASM is loaded by the background page only; do not expose it to web pages"
  );
  assert.ok(!mv2.permissions.includes("<all_urls>"), "no blanket host permission");
  assert.ok(mv2.browser_specific_settings?.gecko?.id, "gecko.id must be configured for Firefox");

  const referencedFiles = [
    ...mv2.background.scripts,
    mv2.browser_action.default_popup,
    ...mv2.content_scripts.flatMap((cs) => [...(cs.js || []), ...(cs.css || [])]),
  ];
  assertFilesExist(referencedFiles, "manifest.json");
});

test("manifest.chromium-mv3.json (Chromium MV3) is structurally valid and all referenced source files exist", () => {
  const mv3 = readJson("manifest.chromium-mv3.json");
  assert.equal(mv3.manifest_version, 3);
  assert.equal(mv3.name, "GrammarCraft");
  assert.equal(mv3.background?.service_worker, "background.js");
  assert.equal(mv3.background?.scripts, undefined, "MV3 must not use MV2 background.scripts");
  assert.equal(mv3.browser_action, undefined, "MV3 must use action instead of browser_action");
  assert.equal(mv3.action?.default_popup, "popup.html");
  assert.ok(Array.isArray(mv3.permissions) && mv3.permissions.includes("storage"));
  assert.ok(
    !mv3.permissions.includes("<all_urls>"),
    "MV3 must put <all_urls> in host_permissions, not permissions"
  );
  assert.ok(Array.isArray(mv3.host_permissions) && mv3.host_permissions.length > 0);
  for (const hp of mv3.host_permissions) {
    assert.match(hp, /^http:\/\/(127\.0\.0\.1|localhost|\[::1\])\/\*$/, "host permissions must be loopback only");
  }
  assert.ok(Array.isArray(mv3.content_scripts) && mv3.content_scripts.length >= 1);
  assert.deepEqual(mv3.content_scripts[0].js, ["lib/text_utils.js", "content.js"]);
  assert.deepEqual(mv3.content_scripts[0].css, ["content.css"]);

  assert.equal(mv3.web_accessible_resources, undefined, "WASM must not be web-accessible");
  assert.match(mv3.content_security_policy?.extension_pages || "", /'wasm-unsafe-eval'/);

  const referencedFiles = [
    mv3.background.service_worker,
    mv3.action.default_popup,
    ...mv3.content_scripts.flatMap((cs) => [...(cs.js || []), ...(cs.css || [])]),
  ];
  assertFilesExist(referencedFiles, "manifest.chromium-mv3.json");
});

// ---------------------------------------------------------------------------
// 2. lib/text_utils.js pure helpers (UTF-8, single-word, URL/host, constants)
// ---------------------------------------------------------------------------

test("lib/text_utils.js converts UTF-8 byte offsets and UTF-16 char indices across PT-BR accents and emojis", () => {
  assert.equal(textUtils.IDLE_DEBOUNCE_MS, 850);
  assert.equal(textUtils.FOCUS_SETTLE_MS, 250);
  assert.equal(textUtils.PASTE_SETTLE_MS, 450);

  // 'A'(1) 'ç'(2) 'ã'(2) 'o'(1) ' '(1) 'é'(2) ' '(1) '🚀'(4 bytes, 2 UTF-16 code units) ' '(1) 'café'(5) ' '(1) '✨'(3 bytes, 1 UTF-16 unit)
  const sample = "Ação é 🚀 café ✨!";

  // Check exact char <-> byte mapping for accented characters and emojis
  assert.equal(textUtils.charIndexToUtf8Byte(sample, 0), 0);
  assert.equal(textUtils.charIndexToUtf8Byte(sample, 1), 1); // after 'A'
  assert.equal(textUtils.charIndexToUtf8Byte(sample, 2), 3); // after 'Aç'
  assert.equal(textUtils.charIndexToUtf8Byte(sample, 3), 5); // after 'Açã'
  assert.equal(textUtils.charIndexToUtf8Byte(sample, 4), 6); // after 'Ação'

  const rocketIdx = sample.indexOf("🚀");
  const rocketByteStart = textUtils.charIndexToUtf8Byte(sample, rocketIdx);
  const rocketByteEnd = textUtils.charIndexToUtf8Byte(sample, rocketIdx + 2); // surrogate pair
  assert.equal(rocketByteEnd - rocketByteStart, 4);
  assert.equal(textUtils.utf8ByteToCharIndex(sample, rocketByteStart), rocketIdx);
  assert.equal(textUtils.utf8ByteToCharIndex(sample, rocketByteEnd), rocketIdx + 2);
  assert.equal(textUtils.utf8ByteSlice(sample, rocketByteStart, rocketByteEnd), "🚀");

  const cafeIdx = sample.indexOf("café");
  const cafeByteStart = textUtils.charIndexToUtf8Byte(sample, cafeIdx);
  const cafeByteEnd = textUtils.charIndexToUtf8Byte(sample, cafeIdx + "café".length);
  assert.equal(cafeByteEnd - cafeByteStart, 5);
  assert.equal(textUtils.utf8ByteSlice(sample, cafeByteStart, cafeByteEnd), "café");
  assert.equal(
    textUtils.applyUtf8ByteReplacement(sample, cafeByteStart, cafeByteEnd, "chá"),
    "Ação é 🚀 chá ✨!"
  );

  // Clamping edge cases
  assert.equal(textUtils.utf8ByteToCharIndex(sample, -10), 0);
  assert.equal(textUtils.utf8ByteToCharIndex(sample, 9999), sample.length);
  assert.equal(textUtils.charIndexToUtf8Byte(sample, -5), 0);
  assert.equal(
    textUtils.charIndexToUtf8Byte(sample, 9999),
    new TextEncoder().encode(sample).length
  );
});

test("lib/text_utils.js single-word dictionary predicate, hostname normalization, and globalThis attachment", () => {
  // Single-word predicate
  assert.equal(textUtils.isSingleWordSnippet("proejto"), true);
  assert.equal(textUtils.isSingleWordSnippet("ação"), true);
  assert.equal(textUtils.isSingleWordSnippet("  café  "), true);
  assert.equal(textUtils.isSingleWordSnippet("guarda-chuva"), true);
  assert.equal(textUtils.isSingleWordSnippet("d'água"), true);

  assert.equal(textUtils.isSingleWordSnippet(""), false);
  assert.equal(textUtils.isSingleWordSnippet("a"), false);
  assert.equal(textUtils.isSingleWordSnippet("duas palavras"), false);
  assert.equal(textUtils.isSingleWordSnippet("erro."), false);
  assert.equal(textUtils.isSingleWordSnippet("12345"), false);
  assert.equal(textUtils.isSingleWordSnippet("a".repeat(65)), false);
  assert.equal(textUtils.isSingleWordSnippet(null), false);

  // Normalization helpers
  assert.equal(textUtils.normalizeDictionaryWord("  GrammarCraft  "), "grammarcraft");
  assert.equal(textUtils.normalizeHostname("https://Docs.Google.COM:443/document/d/1"), "docs.google.com");
  assert.equal(textUtils.normalizeHostname("  Example.ORG. "), "example.org");
  assert.equal(textUtils.normalizeHostname("   "), "");
  assert.equal(textUtils.normalizeLoopbackUrl("http://localhost:47891/v1/health"), "http://localhost:47891");
  assert.throws(() => textUtils.normalizeLoopbackUrl("http://10.0.0.1:47891"), /blocked for privacy/i);

  // Verify browser global attachment in a clean vm context (no `module`)
  const browserSandbox = { TextEncoder, TextDecoder, URL };
  browserSandbox.globalThis = browserSandbox;
  vm.runInContext(TEXT_UTILS_SRC, vm.createContext(browserSandbox), { filename: "lib/text_utils.js" });
  assert.ok(browserSandbox.GrammarCraftTextUtils);
  assert.equal(browserSandbox.GrammarCraftTextUtils.IDLE_DEBOUNCE_MS, 850);
  assert.equal(typeof browserSandbox.GrammarCraftTextUtils.utf8ByteToCharIndex, "function");
});

// ---------------------------------------------------------------------------
// 3. background.js behavior in a clean VM harness
// ---------------------------------------------------------------------------

test("background.js enforces loopback-only daemon URL validation", async () => {
  const harness = createBackgroundHarness();

  const rejectedUrls = [
    "http://example.com:47891",
    "http://192.168.1.50:47891",
    "https://127.0.0.1:47891",
    "http://user:pass@127.0.0.1:47891",
    "not a url",
  ];
  for (const badUrl of rejectedUrls) {
    const res = await harness.send({
      type: "updateSettings",
      settings: { daemonUrl: badUrl },
    });
    assert.equal(res.ok, false, `expected ${badUrl} to be rejected`);
    assert.ok(typeof res.error === "string" && res.error.length > 0);
  }

  const ok1 = await harness.send({
    type: "updateSettings",
    settings: { daemonUrl: "http://127.0.0.1:47891/extra/path" },
  });
  assert.equal(ok1.ok, true);
  assert.equal(ok1.settings.daemonUrl, "http://127.0.0.1:47891");

  const ok2 = await harness.send({
    type: "updateSettings",
    settings: { daemonUrl: "http://localhost:48000/" },
  });
  assert.equal(ok2.ok, true);
  assert.equal(ok2.settings.daemonUrl, "http://localhost:48000");
});

test("background.js checks local daemon health with Bearer auth and rejects missing token", async () => {
  const harness = createBackgroundHarness({
    storage: {
      daemonUrl: "http://127.0.0.1:47891",
      daemonToken: "secret-local-token",
    },
    onFetch: async (url, init) => {
      assert.equal(url, "http://127.0.0.1:47891/v1/health");
      assert.equal(init.method, "GET");
      assert.equal(init.headers.Authorization, "Bearer secret-local-token");
      return {
        ok: true,
        status: 200,
        async json() {
          return {
            ok: true,
            result: {
              onnx_specialists: ["pt-br-gector", "en-us-gector"],
              version: "0.4.0",
              model_profile: "onnx-int8",
            },
          };
        },
      };
    },
  });

  const healthy = await harness.send({ type: "checkDaemonHealth" });
  assert.equal(healthy.ok, true);
  assert.deepEqual(healthy.onnx_specialists, ["pt-br-gector", "en-us-gector"]);
  assert.equal(healthy.version, "0.4.0");

  const missingToken = await harness.send({
    type: "checkDaemonHealth",
    daemonToken: "",
  });
  assert.equal(missingToken.ok, false);
  assert.match(missingToken.error, /Bearer token/i);
});

test("background.js passes personal_dictionary to WASM and falls back from unreachable daemon to WASM", async () => {
  const harness = createBackgroundHarness({
    storage: {
      engineMode: "daemon",
      daemonUrl: "http://127.0.0.1:47891",
      daemonToken: "tok-123",
      personalDictionary: ["Proejto", "GrammarCraft", "proejto"],
    },
    onFetch: async () => {
      throw new Error("ECONNREFUSED");
    },
  });

  const report = await harness.send({
    type: "analyze",
    text: "Vamos revisar o proejto hoje.",
    lang: "auto",
    fast_only: true,
  });

  assert.equal(report.ok, true);
  assert.equal(report.engine, "wasm");
  assert.equal(report.daemonFallback, true);
  assert.match(report.daemonError, /Unable to reach local daemon/);

  assert.equal(harness.wasmCalls.length, 1);
  assert.equal(harness.wasmCalls[0].exportName, "gc_analyze_json");
  assert.deepEqual(
    [...harness.wasmCalls[0].payload.personal_dictionary],
    ["proejto", "grammarcraft"]
  );
});

test("background.js handles addDictionaryWord normalization, deduplication, daemon/native sync, and clearDictionary", async () => {
  const syncedWords = [];
  const harness = createBackgroundHarness({
    storage: {
      engineMode: "daemon",
      daemonUrl: "http://127.0.0.1:47891",
      daemonToken: "tok-sync",
      personalDictionary: [],
    },
    onFetch: async (url, init) => {
      if (url.endsWith("/v1/dict/add")) {
        syncedWords.push(JSON.parse(init.body).word);
      }
      return {
        ok: true,
        status: 200,
        async json() {
          return { ok: true };
        },
      };
    },
  });

  const emptyRes = await harness.send({ type: "addDictionaryWord", word: "   " });
  assert.equal(emptyRes.ok, false);

  const first = await harness.send({ type: "addDictionaryWord", word: "  GrammarCraft  " });
  assert.equal(first.ok, true);
  assert.equal(first.word, "grammarcraft");
  assert.equal(first.count, 1);
  assert.deepEqual(first.personalDictionary, ["grammarcraft"]);

  // Duplicate with different casing should not increase count
  const dup = await harness.send({ type: "addDictionaryWord", word: "GRAMMARCRAFT" });
  assert.equal(dup.ok, true);
  assert.equal(dup.count, 1);
  assert.deepEqual(dup.personalDictionary, ["grammarcraft"]);
  assert.ok(syncedWords.includes("grammarcraft"), "daemon mode must sync word to /v1/dict/add");

  // Switch to native mode and verify dict.add sync
  await harness.send({ type: "updateSettings", settings: { engineMode: "native" } });
  const second = await harness.send({ type: "addDictionaryWord", word: "StoryTold" });
  assert.equal(second.ok, true);
  assert.equal(second.count, 2);
  assert.deepEqual(second.personalDictionary, ["grammarcraft", "storytold"]);
  assert.ok(
    harness.nativeCalls.some(
      (c) => c.msg.command === "dict.add" && c.msg.params.word === "storytold"
    ),
    "native mode must sync word via dict.add"
  );

  // Clear dictionary
  const cleared = await harness.send({ type: "clearDictionary" });
  assert.equal(cleared.ok, true);
  assert.equal(cleared.count, 0);
  assert.deepEqual(cleared.personalDictionary, []);
  assert.deepEqual([...harness.storageState.personalDictionary], []);
});

test("background.js routes rewrite requests across wasm, daemon fallback, and native fallback", async () => {
  const shortRes = await createBackgroundHarness().send({ type: "rewrite", text: "a" });
  assert.equal(shortRes.ok, true);
  assert.deepEqual(shortRes.proposals, []);

  // Direct WASM rewrite
  const wasmHarness = createBackgroundHarness({
    storage: { engineMode: "wasm" },
    onWasmRewrite: () => ({
      ok: true,
      language: "pt-BR",
      proposals: [
        {
          original: "Tendo em vista que o prazo acabou",
          rewritten: "Porque o prazo acabou",
          reason: "Mais direto",
          savings_chars: 12,
        },
      ],
    }),
  });
  const wasmRw = await wasmHarness.send({
    type: "rewrite",
    text: "Tendo em vista que o prazo acabou.",
    lang: "pt-BR",
  });
  assert.equal(wasmRw.ok, true);
  assert.equal(wasmRw.engine, "wasm");
  assert.equal(wasmRw.proposals.length, 1);
  assert.equal(wasmRw.proposals[0].rewritten, "Porque o prazo acabou");

  // Daemon rewrite falls back to WASM on failure
  const daemonHarness = createBackgroundHarness({
    storage: { engineMode: "daemon", daemonToken: "tok" },
    onFetch: async () => {
      throw new Error("daemon offline");
    },
    onWasmRewrite: () => ({
      ok: true,
      language: "en-US",
      proposals: [{ original: "In order to ship", rewritten: "To ship", reason: "Concise" }],
    }),
  });
  const daemonRw = await daemonHarness.send({
    type: "rewrite",
    text: "In order to ship faster.",
    lang: "en-US",
  });
  assert.equal(daemonRw.ok, true);
  assert.equal(daemonRw.engine, "wasm");
  assert.equal(daemonRw.daemonFallback, true);
  assert.equal(daemonRw.proposals[0].rewritten, "To ship");

  // Native rewrite falls back to WASM on error
  const nativeHarness = createBackgroundHarness({
    storage: { engineMode: "native" },
    onNativeMessage: () => {
      throw new Error("native host missing");
    },
    onWasmRewrite: () => ({
      ok: true,
      language: "pt-BR",
      proposals: [{ original: "a fim de", rewritten: "para", reason: "Concisão" }],
    }),
  });
  const nativeRw = await nativeHarness.send({
    type: "rewrite",
    text: "Fizemos isso a fim de melhorar.",
    lang: "pt-BR",
  });
  assert.equal(nativeRw.ok, true);
  assert.equal(nativeRw.engine, "wasm");
  assert.equal(nativeRw.nativeFallback, true);
  assert.equal(nativeRw.proposals[0].rewritten, "para");
});

// ---------------------------------------------------------------------------
// 4. content.js idle-only proofing invariants, UI hooks, and Google Docs hooks
// ---------------------------------------------------------------------------

test("content.js preserves idle-only proofing invariants, dictionary/rewrite actions, and Google Docs adapter hooks", () => {
  // Idle debounce constant = 850ms (delegated to GrammarCraftTextUtils with 850 fallback)
  assert.match(CONTENT_SRC, /IDLE_DEBOUNCE_MS\s*=\s*TextUtils\s*\?\s*TextUtils\.IDLE_DEBOUNCE_MS\s*:\s*850/);
  assert.equal(textUtils.IDLE_DEBOUNCE_MS, 850);

  // Idle-only typing guards & stale sequence invalidation
  assert.match(CONTENT_SRC, /let isTyping = false;/);
  assert.match(CONTENT_SRC, /let analysisSeq = 0;/);
  assert.match(CONTENT_SRC, /function markUserTyping\(el, delayMs = IDLE_DEBOUNCE_MS\)/);
  assert.match(CONTENT_SRC, /clearUnderlinesWhileTyping\(\);/);
  assert.match(CONTENT_SRC, /if \(seq !== analysisSeq \|\| isTyping \|\| activeElement !== targetSnapshot\)/);

  // Personal dictionary & rewrite UI hooks
  assert.match(CONTENT_SRC, /\+ Dicionário/);
  assert.match(CONTENT_SRC, /addDictionaryWord/);
  assert.match(CONTENT_SRC, /✨ Melhorar frase/);
  assert.match(CONTENT_SRC, /requestSentenceRewrite/);

  // Modern floating pill & dual-mode popover (compact Quick-Fix hover + card list)
  assert.match(CONTENT_SRC, /SVG_BRAND_MARK/);
  assert.match(CONTENT_SRC, /gc-popover-compact/);
  assert.match(CONTENT_SRC, /function createDiffRow\(/);
  assert.match(CONTENT_SRC, /gc-issue-card/);
  assert.match(CONTENT_SRC, /setAttribute\("role", "dialog"\)/);

  // Google Docs canvas adapter hooks
  assert.match(CONTENT_SRC, /docs-texteventtarget-iframe/);
  assert.match(CONTENT_SRC, /function isGoogleDocsLocation\(/);
  assert.match(CONTENT_SRC, /hostname === "docs\.google\.com" && pathname\.startsWith\("\/document\/"\)/);
  assert.match(CONTENT_SRC, /function cleanGoogleDocsText\(/);
  assert.match(CONTENT_SRC, /function extractGoogleDocsDomText\(/);
  assert.match(CONTENT_SRC, /function initGoogleDocsAdapter\(/);
});

test("content.js boots cleanly after lib/text_utils.js and enforces 850ms idle debounce before analyze", () => {
  const docListeners = new Map();
  const winListeners = new Map();
  const scheduledTimers = [];
  const sentMessages = [];

  const mockTextarea = {
    nodeType: 1,
    tagName: "TEXTAREA",
    value: "Vamos revisar o proejto hoje.",
    isConnected: true,
    disabled: false,
    readOnly: false,
    isContentEditable: false,
    getBoundingClientRect: () => ({ left: 10, top: 10, width: 320, height: 120, right: 330, bottom: 130 }),
    getAttribute: () => null,
    closest: () => null,
  };

  const makeMockEl = () => ({
    style: {},
    className: "",
    classList: { toggle: () => {}, add: () => {}, remove: () => {}, contains: () => false },
    dataset: {},
    hidden: false,
    children: [],
    appendChild(child) {
      this.children.push(child);
      return child;
    },
    addEventListener: () => {},
    setAttribute: () => {},
    contains: () => false,
    attachShadow() {
      return { appendChild: () => {} };
    },
  });

  const mockDocument = {
    activeElement: null,
    documentElement: makeMockEl(),
    body: makeMockEl(),
    createElement: () => makeMockEl(),
    addEventListener(type, fn) {
      if (!docListeners.has(type)) {
        docListeners.set(type, []);
      }
      docListeners.get(type).push(fn);
    },
  };

  const mockWindow = {
    location: { hostname: "example.com", pathname: "/editor" },
    innerWidth: 1280,
    innerHeight: 800,
    matchMedia: () => ({ matches: false }),
    getComputedStyle: () => ({
      display: "block",
      visibility: "visible",
      opacity: "1",
      backgroundColor: "rgb(255, 255, 255)",
    }),
    addEventListener(type, fn) {
      if (!winListeners.has(type)) {
        winListeners.set(type, []);
      }
      winListeners.get(type).push(fn);
    },
    requestAnimationFrame: () => 1,
    cancelAnimationFrame: () => {},
  };
  mockWindow.top = mockWindow;

  let nextTimerId = 1;
  const sandbox = {
    window: mockWindow,
    document: mockDocument,
    Node: { ELEMENT_NODE: 1, TEXT_NODE: 3 },
    Element: Object,
    HTMLElement: Object,
    browser: {
      runtime: {
        sendMessage(msg) {
          sentMessages.push(msg);
          return Promise.resolve({ ok: true, issues: [] });
        },
      },
    },
    TextEncoder,
    TextDecoder,
    URL,
    Set,
    Map,
    Date,
    setTimeout(fn, ms) {
      const id = nextTimerId++;
      scheduledTimers.push({ id, fn, ms, cleared: false });
      return id;
    },
    clearTimeout(id) {
      const entry = scheduledTimers.find((t) => t.id === id);
      if (entry) {
        entry.cleared = true;
      }
    },
    requestAnimationFrame: () => 1,
    cancelAnimationFrame: () => {},
    console,
  };
  sandbox.globalThis = sandbox;

  const ctx = vm.createContext(sandbox);
  vm.runInContext(TEXT_UTILS_SRC, ctx, { filename: "lib/text_utils.js" });
  vm.runInContext(CONTENT_SRC, ctx, { filename: "content.js" });

  assert.equal(mockWindow.__GRAMMARCRAFT_OVERLAY_LOADED__, true);
  assert.ok(docListeners.has("keydown"), "content.js must listen for keydown");
  assert.ok(docListeners.has("input"), "content.js must listen for input");
  assert.ok(docListeners.has("paste"), "content.js must listen for paste");

  // Simulate user typing into textarea: MUST NOT send analyze immediately, MUST debounce at 850ms.
  for (const handler of docListeners.get("keydown")) {
    handler({ key: "a", target: mockTextarea, composedPath: () => [mockTextarea] });
  }
  assert.equal(sentMessages.length, 0, "must not analyze while user is actively typing");

  const activeTimers = scheduledTimers.filter((t) => !t.cleared);
  assert.equal(activeTimers.length, 1, "expected exactly one active idle debounce timer");
  assert.equal(activeTimers[0].ms, 850, "idle debounce timer must be 850ms");

  // Fire the 850ms idle timer -> now analyze message is sent
  activeTimers[0].fn();
  assert.equal(sentMessages.length, 1);
  assert.equal(sentMessages[0].type, "analyze");
  assert.equal(sentMessages[0].text, "Vamos revisar o proejto hoje.");
});

// ---------------------------------------------------------------------------
// Safe edits: a correction is written only where it was computed
// ---------------------------------------------------------------------------

const BLOCKS = new Set(["DIV", "P"]);

/** Smallest DOM that content.js needs: elements, text nodes, ranges and insertText. */
class FakeNode {
  constructor(tagName, text = null) {
    this.tagName = tagName;
    this.nodeType = text === null ? 1 : 3;
    this.nodeValue = text;
    this.childNodes = [];
    this.parentElement = null;
    this.attrs = {};
    this.listeners = {};
    this.style = {};
    this.dataset = {};
    this.className = "";
    this.hidden = false;
    this.isConnected = true;
    this.classList = { toggle() {}, add() {}, remove() {}, contains: () => false };
  }
  appendChild(child) {
    child.parentElement = this;
    this.childNodes.push(child);
    return child;
  }
  remove() {}
  get firstChild() {
    return this.childNodes[0] || null;
  }
  get isContentEditable() {
    if (this.attrs.contenteditable) {
      return this.attrs.contenteditable !== "false";
    }
    return Boolean(this.parentElement && this.parentElement.isContentEditable);
  }
  getAttribute(name) {
    return this.attrs[name] ?? null;
  }
  setAttribute(name, value) {
    this.attrs[name] = String(value);
  }
  get textContent() {
    return this.nodeType === 3 ? this.nodeValue : this.childNodes.map((c) => c.textContent).join("");
  }
  set textContent(value) {
    this.childNodes = [];
    if (value) {
      this.appendChild(new FakeNode("#text", String(value)));
    }
  }
  // Like a browser: blocks are separated by newlines that no text node holds.
  get innerText() {
    if (this.nodeType === 3) {
      return this.nodeValue;
    }
    return this.childNodes.reduce((out, child) => {
      const sep = out && BLOCKS.has(child.tagName) ? "\n" : "";
      return out + sep + child.innerText;
    }, "");
  }
  set innerText(value) {
    this.textContent = value;
  }
  set innerHTML(_value) {
    this.childNodes = [];
  }
  addEventListener(type, fn) {
    this.listeners[type] = fn;
  }
  // isTrusted is what a browser sets on real input and never on a script's events.
  fire(type, isTrusted = true) {
    this.listeners[type]?.({ isTrusted, preventDefault() {}, stopPropagation() {} });
  }
  dispatchEvent() {}
  focus() {}
  contains() {
    return false;
  }
  attachShadow({ mode }) {
    const root = new FakeNode("#shadow");
    this.shadowRoot = mode === "open" ? root : null;
    return root;
  }
  getBoundingClientRect() {
    return { left: 10, top: 10, width: 320, height: 120, right: 330, bottom: 130 };
  }
}

function h(tagName, attrs, ...children) {
  const el = new FakeNode(tagName);
  Object.assign(el.attrs, attrs);
  for (const child of children) {
    el.appendChild(typeof child === "string" ? new FakeNode("#text", child) : child);
  }
  return el;
}

function textNodes(node) {
  return node.nodeType === 3 ? [node] : node.childNodes.flatMap(textNodes);
}

function markup(node) {
  if (node.nodeType === 3) {
    return node.nodeValue;
  }
  return `<${node.tagName}>${node.childNodes.map(markup).join("")}</${node.tagName}>`;
}

/** An issue as the WASM engine reports it: UTF-8 byte offsets into the analyzed text. */
function issueAt(text, word, nth, replacement) {
  let at = -1;
  for (let i = 0; i <= nth; i += 1) {
    at = text.indexOf(word, at + 1);
  }
  const start = Buffer.byteLength(text.slice(0, at));
  return {
    rule_id: `test.${word}.${nth}`,
    category: "Spelling",
    start,
    end: start + Buffer.byteLength(word),
    replacements: [replacement],
  };
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** `editor` decides when typed text reaches the DOM: now, later, or never. */
async function openField(
  field,
  analyzed,
  issues,
  proposals = [],
  editor = (apply) => apply(),
  check,
  location = { hostname: "example.com", pathname: "/editor" }
) {
  const sent = [];
  const docListeners = {};
  const timers = [];
  const created = [];
  let range = null;

  const makeRange = () => ({
    setStart(node, offset) {
      Object.assign(this, { startNode: node, startOffset: offset });
    },
    setEnd(node, offset) {
      Object.assign(this, { endNode: node, endOffset: offset });
    },
    getClientRects: () => [],
    toString() {
      const all = textNodes(field);
      const from = all.indexOf(this.startNode);
      const to = all.indexOf(this.endNode);
      return all
        .slice(from, to + 1)
        .map((n, i) =>
          n.nodeValue.slice(
            i === 0 ? this.startOffset : 0,
            i === to - from ? this.endOffset : undefined
          )
        )
        .join("");
    },
  });
  const selection = {
    get rangeCount() {
      return range ? 1 : 0;
    },
    getRangeAt: () => range,
    removeAllRanges() {
      range = null;
    },
    addRange(next) {
      range = next;
    },
    selectAllChildren() {
      range = "all";
    },
    toString: () => "",
  };
  let writes = 0;
  const execCommand = (command, _ui, value = "") => {
    if (field.tagName === "TEXTAREA") {
      const [start, end] = field.selected;
      writes += 1;
      field.value = field.value.slice(0, start) + value + field.value.slice(end);
      return true;
    }
    if (range === "all") {
      field.textContent = value;
      return true;
    }
    if (!range) {
      return false;
    }
    writes += 1;
    const target = { ...range };
    editor(() => type(target, value));
    return true;
  };
  const type = (range, value) => {
    const all = textNodes(field);
    const from = all.indexOf(range.startNode);
    const to = all.indexOf(range.endNode);
    const tail = range.endNode.nodeValue.slice(range.endOffset);
    for (const node of all.slice(from + 1, to + 1)) {
      node.nodeValue = "";
    }
    const head = range.startNode.nodeValue.slice(0, range.startOffset);
    range.startNode.nodeValue = head + value + (from === to ? tail : "");
    if (from !== to) {
      range.endNode.nodeValue = tail;
    }
    return true;
  };

  const document = {
    activeElement: field,
    documentElement: new FakeNode("HTML"),
    body: new FakeNode("BODY"),
    createElement(tag) {
      const el = new FakeNode(tag.toUpperCase());
      created.push(el);
      return el;
    },
    createRange: makeRange,
    querySelector: () => null,
    querySelectorAll: () => [],
    dispatchEvent() {},
    createTreeWalker(root) {
      const all = textNodes(root);
      return { nextNode: () => all.shift() || null };
    },
    execCommand,
    addEventListener(type, fn) {
      (docListeners[type] ||= []).push(fn);
    },
  };
  const window = {
    location,
    innerWidth: 1280,
    innerHeight: 800,
    matchMedia: () => ({ matches: false }),
    getComputedStyle: () => ({}),
    getSelection: () => selection,
    addEventListener() {},
    HTMLTextAreaElement: { prototype: {} },
    HTMLInputElement: { prototype: {} },
  };
  window.top = window;

  const sandbox = {
    window,
    document,
    Node: { ELEMENT_NODE: 1, TEXT_NODE: 3 },
    NodeFilter: { SHOW_TEXT: 4 },
    Event: class {},
    InputEvent: class {},
    browser: {
      runtime: {
        sendMessage: async (msg) => {
          sent.push(msg.type);
          if (msg.type === "rewrite") {
            return { ok: true, proposals };
          }
          return check ? check(msg) : { ok: true, issues };
        },
      },
    },
    TextEncoder,
    TextDecoder,
    URL,
    // Short waits (the write poll) run by themselves; debounces are fired by hand.
    setTimeout: (fn, ms) => {
      const timer = { fn, ms };
      if (ms <= 50) {
        setTimeout(() => timer.fn?.(), ms);
      }
      return timers.push(timer);
    },
    clearTimeout: (id) => {
      if (timers[id - 1]) {
        timers[id - 1].fn = null;
      }
    },
    requestAnimationFrame: () => 1,
    cancelAnimationFrame() {},
    setInterval: () => 0,
    console,
  };
  sandbox.globalThis = sandbox;
  const ctx = vm.createContext(sandbox);
  vm.runInContext(TEXT_UTILS_SRC, ctx);
  vm.runInContext(CONTENT_SRC, ctx);

  // The initial focus schedules the first analysis; run it.
  assert.equal(field.tagName === "TEXTAREA" ? field.value : field.innerText, analyzed);
  timers[0]?.fn?.();
  await new Promise((resolve) => setImmediate(resolve));

  const withClass = (name) => created.filter((el) => el.className.split(" ").includes(name));
  const textOf = (el) => el.textContent;
  return {
    writes: () => writes,
    sent,
    created,
    host: () => created.find((el) => el.tagName === "GRAMMARCRAFT-OVERLAY"),
    /** Fires the pending debounce, if any, and lets the reply arrive. */
    async runCheck() {
      const timer = timers.findLast((t) => t.fn && t.ms > 50 && t.ms <= 850);
      assert.ok(timer, "no check is scheduled");
      const { fn } = timer;
      timer.fn = null;
      fn();
      await sleep(5);
    },
    /** Lets the longest wait run out, as when a reply never comes. */
    async expire() {
      timers.findLast((t) => t.fn && t.ms >= 10000)?.fn();
      await sleep(5);
    },
    pill: () => {
      const pill = withClass("gc-pill")[0];
      return { text: pill.textContent, name: pill.getAttribute("aria-label"), title: pill.title };
    },
    panel: () => withClass("gc-popover")[0].textContent,
    /** A keystroke reaching the field, real unless said otherwise. */
    pressKey(key = "a", isTrusted = true) {
      for (const fn of docListeners.keydown) {
        fn({ key, isTrusted, target: field, composedPath: () => [field] });
      }
    },
    outsideClick(isTrusted = true) {
      for (const fn of docListeners.mousedown) {
        fn({ isTrusted, composedPath: () => [] });
      }
    },
    openPanel: () => withClass("gc-pill")[0].fire("click"),
    /** Clicks the newest button with this label (replacement, "apply all", "rewrite"…). */
    async click(label, { settle = 120 } = {}) {
      const button = created.findLast((el) => el.tagName === "BUTTON" && textOf(el) === label);
      assert.ok(button, `no button labelled ${label}`);
      button.fire("click");
      if (settle !== null) {
        await sleep(settle);
      }
    },
    notice: () => {
      const toast = withClass("gc-toast")[0];
      if (!toast.textContent) {
        return null;
      }
      return { role: toast.getAttribute("role"), text: toast.textContent };
    },
  };
}

function textarea(value) {
  const el = h("TEXTAREA", {});
  el.value = value;
  el.focus = () => {};
  el.setSelectionRange = (start, end) => {
    el.selected = [start, end];
  };
  return el;
}

test("a repeated word in a multi-block editor is fixed at the flagged occurrence", async () => {
  const paragraphs = ["a teh", "b", "c", "d teh"];
  const editor = h("DIV", { contenteditable: "true" }, ...paragraphs.map((t) => h("P", {}, t)));
  const text = paragraphs.join("\n");
  const ui = await openField(editor, text, [issueAt(text, "teh", 1, "the")]);

  ui.openPanel();
  await ui.click("the");

  assert.deepEqual(editor.childNodes.map((p) => p.textContent), ["a teh", "b", "c", "d the"]);
});

test("a fix is refused, and announced, when the text changed since analysis", async () => {
  const field = textarea("I saw teh cat");
  const ui = await openField(field, field.value, [issueAt(field.value, "teh", 0, "the")]);
  ui.openPanel();
  field.value = "Yesterday I saw teh cat";

  await ui.click("the");

  assert.equal(field.value, "Yesterday I saw teh cat");
  assert.equal(ui.notice().role, "status");
  assert.match(ui.notice().text, /O texto mudou/);
});

test("a span that cannot be edited in place leaves the rich editor untouched", async () => {
  const cases = [
    // across two blocks
    [h("DIV", { contenteditable: "true" }, h("P", {}, h("B", {}, "one")), h("P", {}, "two")),
      "one\ntwo", "one\ntwo"],
    // into a non-editable mention
    [h("DIV", { contenteditable: "true" }, "hi ", h("SPAN", { contenteditable: "false" }, "@ana"), "!"),
      "hi @ana!", "@ana"],
  ];
  for (const [editor, text, word] of cases) {
    const before = markup(editor);
    const ui = await openField(editor, text, [issueAt(text, word, 0, "x")]);
    ui.openPanel();
    await ui.click("x");
    assert.equal(markup(editor), before);
    assert.match(ui.notice().text, /com segurança/);
  }
});

test("a second issue still lands correctly after a first fix of different length", async () => {
  const field = textarea("Ths is teh end");
  const ui = await openField(field, field.value, [
    issueAt(field.value, "Ths", 0, "This here"),
    issueAt(field.value, "teh", 0, "the"),
  ]);
  ui.openPanel();
  await ui.click("This here");
  ui.openPanel();
  await ui.click("the");

  assert.equal(field.value, "This here is the end");
});

test("apply-all with one stale edit changes nothing and says how many applied", async () => {
  const editor = h("DIV", { contenteditable: "true" }, h("P", {}, "teh a"), h("P", {}, "recieve b"));
  const text = "teh a\nrecieve b";
  const ui = await openField(editor, text, [
    issueAt(text, "teh", 0, "the"),
    issueAt(text, "recieve", 0, "receive"),
  ]);
  ui.openPanel();
  textNodes(editor)[1].nodeValue = "believe b";
  const before = markup(editor);

  await ui.click("Corrigir tudo");

  assert.equal(markup(editor), before);
  assert.match(ui.notice().text, /Aplicadas 0 de 2/);
});

test("a rewrite whose original is gone does not overwrite what is there now", async () => {
  const field = textarea("In order to win, train.");
  const ui = await openField(field, field.value, [], [
    { original: "In order to", rewritten: "To", start: 0, end: 11, char_start: 0, char_end: 11 },
  ]);
  ui.openPanel();
  await ui.click("✨ Melhorar frase");
  field.value = "Completely different words.";

  await ui.click("Aplicar");

  assert.equal(field.value, "Completely different words.");
});

test("a rich-editor fix is written within the click, leaving no word selected to type over", async () => {
  const field = h("DIV", { contenteditable: "true" }, h("P", {}, "teh a"));
  const ui = await openField(field, "teh a", [issueAt("teh a", "teh", 0, "the")]);
  ui.openPanel();
  await ui.click("the", { settle: null });

  assert.equal(field.innerText, "the a");
});

test("textarea fixes are typed natively, apply-all as a single undo step", async () => {
  const field = textarea("teh a, recieve b");
  const ui = await openField(field, field.value, [
    issueAt(field.value, "teh", 0, "the"),
    issueAt(field.value, "recieve", 0, "receive"),
  ]);
  ui.openPanel();
  await ui.click("Corrigir tudo");

  assert.equal(field.value, "the a, receive b");
  assert.equal(ui.writes(), 1);
});

const lateEditors = {
  microtask: (apply) => queueMicrotask(apply),
  timer: (apply) => setTimeout(apply, 30),
};

for (const [name, editor] of Object.entries(lateEditors)) {
  test(`apply-all reaches an editor that applies each change late (${name})`, async () => {
    const field = h("DIV", { contenteditable: "true" }, h("P", {}, "teh a"), h("P", {}, "recieve b"));
    const text = "teh a\nrecieve b";
    const issues = [issueAt(text, "teh", 0, "the"), issueAt(text, "recieve", 0, "receive")];
    const ui = await openField(field, text, issues, [], editor);
    ui.openPanel();
    await ui.click("Corrigir tudo", { settle: 200 });

    assert.equal(field.innerText, "the a\nreceive b");
    assert.equal(ui.notice(), null);
  });
}

test("an editor that claims beforeinput is not typed into a second time", async () => {
  const field = h("DIV", { contenteditable: "true" }, h("P", {}, "teh a"));
  const ui = await openField(field, "teh a", [issueAt("teh a", "teh", 0, "the")]);
  field.dispatchEvent = () => {
    queueMicrotask(() => {
      textNodes(field)[0].nodeValue = "the a";
    });
    return false;
  };
  ui.openPanel();
  await ui.click("the");

  assert.equal(ui.writes(), 0);
  assert.equal(field.innerText, "the a");
  assert.equal(ui.notice(), null);
});

test("an editor that never applies the change is written once and reported as unchanged", async () => {
  const field = h("DIV", { contenteditable: "true" }, h("P", {}, "teh a"));
  const ui = await openField(field, "teh a", [issueAt("teh a", "teh", 0, "the")], [], () => {});
  ui.openPanel();
  await ui.click("the", { settle: 700 });

  assert.equal(ui.writes(), 1);
  assert.equal(field.innerText, "teh a");
  assert.match(ui.notice().text, /^Nada foi alterado/);
});

test("typing during the wait ends apply-all without claiming nothing changed", async () => {
  const field = h("DIV", { contenteditable: "true" }, h("P", {}, "teh a"), h("P", {}, "recieve b"));
  const text = "teh a\nrecieve b";
  let applyLate;
  const ui = await openField(
    field,
    text,
    [issueAt(text, "teh", 0, "the"), issueAt(text, "recieve", 0, "receive")],
    [],
    (apply) => {
      applyLate = apply;
    }
  );
  ui.openPanel();
  await ui.click("Corrigir tudo", { settle: 0 });
  while (!applyLate) {
    await sleep(5);
  }
  textNodes(field)[0].nodeValue = "teh a!";
  ui.pressKey();
  await sleep(100);

  assert.equal(ui.writes(), 1);
  assert.equal(textNodes(field)[0].nodeValue, "teh a!");
  assert.doesNotMatch(ui.notice().text, /Nada foi alterado/);
});

// ---------------------------------------------------------------------------
// Sender validation, token redaction, loopback-only daemon URL
// ---------------------------------------------------------------------------

test("background.js rejects messages from other extensions and from missing senders", async () => {
  const harness = createBackgroundHarness({ storage: { daemonToken: "secret" } });
  for (const sender of [FOREIGN_SENDER, {}, null]) {
    const res = await harness.send({ type: "getStatus" }, sender);
    assert.equal(res.ok, false);
    assert.equal(res.settings, undefined);
  }
});

test("background.js blocks settings-mutating messages from content scripts but keeps legit ones working", async () => {
  const harness = createBackgroundHarness({ storage: { daemonToken: "secret" } });
  for (const msg of [
    { type: "updateSettings", settings: { daemonToken: "evil", engineMode: "daemon" } },
    { type: "clearDictionary" },
    { type: "checkDaemonHealth", daemonUrl: "http://127.0.0.1:1", daemonToken: "x" },
  ]) {
    const res = await harness.send(msg, CONTENT_SENDER);
    assert.equal(res.ok, false, `${msg.type} must be refused for content scripts`);
  }
  assert.equal(harness.storageState.daemonToken, "secret");
  assert.notEqual(harness.storageState.engineMode, "daemon");

  const add = await harness.send({ type: "addDictionaryWord", word: "Foo" }, CONTENT_SENDER);
  assert.equal(add.ok, true);
  const toggle = await harness.send({ type: "toggleHostDisabled", host: "example.com" }, CONTENT_SENDER);
  assert.equal(toggle.ok, true);
  const analyze = await harness.send({ type: "analyze", text: "Olá mundo." }, CONTENT_SENDER);
  assert.equal(analyze.ok, true);

  // Extension pages may still update settings.
  const upd = await harness.send({ type: "updateSettings", settings: { lang: "en" } });
  assert.equal(upd.ok, true);
});

test("getStatus and toggleHostDisabled never return daemonToken to content scripts", async () => {
  const harness = createBackgroundHarness({ storage: { daemonToken: "secret-token" } });
  const fromContent = await harness.send({ type: "getStatus" }, CONTENT_SENDER);
  assert.equal(fromContent.ok, true);
  assert.ok(!JSON.stringify(fromContent).includes("secret-token"));
  assert.ok(Array.isArray(fromContent.settings.disabledHosts), "disabledHosts still available");

  const toggled = await harness.send({ type: "toggleHostDisabled", host: "a.com" }, CONTENT_SENDER);
  assert.ok(!JSON.stringify(toggled).includes("secret-token"));

  const fromPopup = await harness.send({ type: "getStatus" });
  assert.equal(fromPopup.settings.daemonToken, "secret-token");
});

test("updateSettings only accepts loopback http daemon URLs", async () => {
  const harness = createBackgroundHarness();
  for (const url of ["http://evil.example.com:47891", "https://127.0.0.1:47891", "http://127.0.0.1.evil.com"]) {
    const res = await harness.send({ type: "updateSettings", settings: { daemonUrl: url } });
    assert.equal(res.ok, false, url);
  }
  for (const url of ["http://127.0.0.1:1234", "http://localhost:1234", "http://[::1]:1234"]) {
    const res = await harness.send({ type: "updateSettings", settings: { daemonUrl: url } });
    assert.equal(res.ok, true, url);
  }
});

// ---------------------------------------------------------------------------
// A failed check is not clean text
// ---------------------------------------------------------------------------

/** Behaves like the engine: refuses empty text and flags every "teh" it is sent. */
function fakeEngine(msg) {
  if (!msg.text) {
    return { ok: false, error: "empty text" };
  }
  const issues = [...msg.text.matchAll(/teh/g)].map((_m, nth) => {
    const issue = issueAt(msg.text, "teh", nth, "the");
    const offset = msg.offset || 0;
    return { ...issue, rule_id: "test.teh", start: issue.start + offset, end: issue.end + offset };
  });
  return { ok: true, issues };
}

async function openChecked(value, check) {
  const field = textarea(value);
  const ui = await openField(field, value, [], [], undefined, check);
  await sleep(5);
  const edit = async (next) => {
    field.value = next;
    ui.pressKey();
    await ui.runCheck();
  };
  return { field, ui, edit };
}

test("emptying one line keeps the issues of the other lines", async () => {
  const { ui, edit } = await openChecked("teh a\nb\nteh c", fakeEngine);
  assert.equal(ui.pill().text, "2");

  await edit("teh a\n\nteh c");

  assert.equal(ui.pill().text, "2");
});

const failures = {
  "an ok:false report": () => ({ ok: false, error: "boom" }),
  "a rejected message": () => Promise.reject(new Error("no background")),
  "a missing reply": () => undefined,
  "a reply that never comes": () => new Promise(() => {}),
};

for (const [name, failure] of Object.entries(failures)) {
  test(`${name} shows that the text was not checked, and retry works`, async () => {
    let broken = true;
    const { ui } = await openChecked("all good here", (msg) =>
      broken ? failure() : fakeEngine(msg)
    );
    await ui.expire();

    assert.match(ui.pill().name || "", /Não foi possível verificar/);
    assert.doesNotMatch(ui.pill().title, /tudo certo/);
    assert.match(ui.notice().text, /Não foi possível verificar/);
    ui.openPanel();
    assert.doesNotMatch(ui.panel(), /Tudo certo/);

    broken = false;
    await ui.click("Tentar de novo");

    assert.match(ui.pill().name, /tudo certo/);
  });
}

test("a failed check keeps the issues the new text still proves, and no others", async () => {
  let broken = false;
  const { ui, edit } = await openChecked("teh a\nteh b", (msg) =>
    broken ? { ok: false } : fakeEngine(msg)
  );
  broken = true;

  await edit("teh a\nxx b");
  ui.openPanel();

  assert.match(ui.panel(), /Não foi possível verificar/);
  assert.equal(ui.panel().match(/Ignorar/g)?.length, 1);
});

test("a reply for an older text is ignored and the newer text is checked", async () => {
  const sent = [];
  let release;
  const field = textarea("teh old");
  const ui = await openField(field, field.value, [], [], undefined, (msg) => {
    sent.push(msg.text);
    return sent.length === 1 ? new Promise((resolve) => (release = resolve)) : fakeEngine(msg);
  });
  field.value = "new and clean"; // changed by the page: no input event

  release(fakeEngine({ text: "teh old" }));
  await sleep(5);
  assert.notEqual(ui.pill().text, "1");
  assert.doesNotMatch(ui.pill().title, /tudo certo/);

  await ui.runCheck();

  assert.equal(sent.at(-1), "new and clean");
  assert.match(ui.pill().title, /tudo certo/);
});

test("offsets stay right after accents and emoji are edited on an earlier line", async () => {
  const { field, ui, edit } = await openChecked("Olá\nAção 🎉 teh fim", fakeEngine);

  await edit("Olá 😀 você\nAção 🎉 teh fim");
  ui.openPanel();
  await ui.click("the");

  assert.equal(field.value, "Olá 😀 você\nAção 🎉 the fim");
});

test("a dismissed issue stays dismissed after an edit earlier in the text", async () => {
  const { ui, edit } = await openChecked("a\nteh b", fakeEngine);
  ui.openPanel();
  await ui.click("Ignorar");

  await edit("a longer line\nteh b");

  assert.match(ui.pill().title, /tudo certo/);
});

test("background.js matches dictionary words by byte offsets when emoji come first", async () => {
  const harness = createBackgroundHarness({
    storage: { personalDictionary: ["teh"] },
    onWasmAnalyze: () => ({
      ok: true,
      // The engine counts characters; a JavaScript string counts each emoji twice.
      issues: [{ rule_id: "r", start: 9, end: 12, char_start: 3, char_end: 6 }],
    }),
  });

  const report = await harness.send({ type: "analyze", text: "🎉🎉 teh" });

  assert.equal(report.issues.length, 0);
});

// ---------------------------------------------------------------------------
// Overlay controls react only to real user input
// ---------------------------------------------------------------------------

/** Every click a script could make on the overlay; returns how many it tried. */
function scriptClicksEverything(ui) {
  const targets = ui.created.filter((el) => el.listeners.click);
  targets.forEach((el) => el.fire("click", false));
  return targets.length;
}

function buttons(ui) {
  return ui.created.filter((el) => el.tagName === "BUTTON" && el.listeners.click);
}

async function assertScriptIsIgnored(ui, field) {
  const before = { text: field.value, panel: ui.panel(), sent: ui.sent.length, notice: ui.notice() };
  assert.ok(scriptClicksEverything(ui) > 0);
  await sleep(20);
  assert.deepEqual(
    { text: field.value, panel: ui.panel(), sent: ui.sent.length, notice: ui.notice() },
    before
  );
}

test("the overlay host exposes no open shadow root", async () => {
  const { ui } = await openChecked("teh a", fakeEngine);
  assert.ok(ui.host(), "the overlay is mounted");
  assert.ok(!ui.host().shadowRoot);
});

test("script clicks on the pill and on every panel control do nothing", async () => {
  const proposals = [{ original: "teh a teh", rewritten: "The a.", label: "Clear" }];
  const field = textarea("teh a teh");
  const issues = fakeEngine({ text: field.value }).issues;
  const ui = await openField(field, field.value, issues, proposals);

  await assertScriptIsIgnored(ui, field);
  assert.equal(ui.panel(), "", "a script cannot open the panel");

  ui.openPanel();
  const labels = buttons(ui).map((b) => b.textContent || b.getAttribute("aria-label"));
  for (const label of ["the", "Corrigir tudo", "+ Dicionário", "Ignorar", "Fechar", "✨ Melhorar frase"]) {
    assert.ok(labels.includes(label), `the panel has ${label}`);
  }
  assert.ok(labels.some((l) => l?.startsWith("Pausar")));
  await assertScriptIsIgnored(ui, field);

  await ui.click("✨ Melhorar frase");
  assert.ok(ui.sent.includes("rewrite"), "a real click still works");
  await assertScriptIsIgnored(ui, field);
});

test("script events cannot close the panel, and real ones can", async () => {
  const { ui } = await openChecked("teh a", fakeEngine);
  ui.openPanel();
  const popover = ui.created.find((el) => el.className === "gc-popover");
  ui.pressKey("Escape", false);
  ui.outsideClick(false);
  assert.equal(popover.hidden, false);
  ui.pressKey("Escape");
  assert.equal(popover.hidden, true);
});

test("a script cannot retry a failed check", async () => {
  const { field, ui } = await openChecked("all good here", () => ({ ok: false }));
  ui.openPanel();
  await assertScriptIsIgnored(ui, field);
});

test("text a page puts in a field is checked but stores nothing", async () => {
  const { field, ui } = await openChecked("fine", fakeEngine);
  field.value = "teh word"; // set by script
  ui.pressKey("a", false);
  await ui.runCheck();
  scriptClicksEverything(ui);
  await sleep(20);
  assert.equal(ui.pill().text, "1");
  assert.deepEqual([...new Set(ui.sent)], ["analyze"]);
});

test("a word is reported as added only when the dictionary took it", async () => {
  const replies = [{ ok: false, full: true }, { ok: true }];
  const { ui } = await openChecked("teh a", (msg) =>
    msg.type === "addDictionaryWord" ? replies.shift() : fakeEngine(msg)
  );
  ui.openPanel();
  await ui.click("+ Dicionário");
  assert.match(ui.notice().text, /cheio/);
  assert.equal(ui.pill().text, "1");

  ui.openPanel();
  await ui.click("+ Dicionário");
  assert.match(ui.notice().text, /adicionada ao dicionário/);
  assert.match(ui.pill().title, /tudo certo/);
});

test("online document controls ignore script clicks", async () => {
  const field = textarea("");
  const ui = await openField(field, "", [], [], undefined, () => ({ ok: true, issues: [] }), {
    hostname: "docs.google.com",
    pathname: "/document/d/x/edit",
  });
  await sleep(5);
  scriptClicksEverything(ui);
  assert.equal(ui.panel(), "");

  ui.openPanel();
  await assertScriptIsIgnored(ui, field);

  buttons(ui).findLast((b) => b.getAttribute("aria-label") === "Fechar").fire("click");
  assert.equal(ui.created.find((el) => el.className === "gc-popover").hidden, true);
});

test("background.js keeps both words when two tabs add at the same time", async () => {
  const harness = createBackgroundHarness({ storage: { personalDictionary: ["old"] } });
  await Promise.all([
    harness.send({ type: "addDictionaryWord", word: "first" }, CONTENT_SENDER),
    harness.send({ type: "toggleHostDisabled", host: "example.com" }, CONTENT_SENDER),
    harness.send({ type: "addDictionaryWord", word: "second" }, CONTENT_SENDER),
  ]);
  assert.deepEqual([...harness.storageState.personalDictionary].sort(), ["first", "old", "second"]);
});

test("background.js refuses a word when the dictionary is full and keeps the old ones", async () => {
  const full = Array.from({ length: 2000 }, (_, i) => `word${i}`);
  const harness = createBackgroundHarness({ storage: { personalDictionary: full } });
  const reply = await harness.send({ type: "addDictionaryWord", word: "extra" }, CONTENT_SENDER);
  assert.equal(reply.ok, false);
  assert.equal(reply.full, true);
  assert.deepEqual([...harness.storageState.personalDictionary], full);

  const known = await harness.send({ type: "addDictionaryWord", word: "word0" }, CONTENT_SENDER);
  assert.equal(known.ok, true);
});
