"use strict";

(() => {
  // Prevent double-injection in iframes or hot reloads.
  if (window.__GRAMMARCRAFT_OVERLAY_LOADED__) {
    return;
  }
  // Never mount an independent overlay inside Google Docs' hidden 1x1 keyboard iframe;
  // the top-frame Google Docs adapter attaches directly to its contentDocument.
  try {
    if (
      window !== window.top &&
      window.frameElement &&
      window.frameElement.classList &&
      window.frameElement.classList.contains("docs-texteventtarget-iframe")
    ) {
      return;
    }
  } catch (_err) {
    // Cross-origin frameElement access throws SecurityError; safe to ignore.
  }
  window.__GRAMMARCRAFT_OVERLAY_LOADED__ = true;

  const isFirefox = typeof browser !== "undefined";
  const api = isFirefox ? browser : chrome;
  const TextUtils =
    typeof globalThis !== "undefined" && globalThis.GrammarCraftTextUtils
      ? globalThis.GrammarCraftTextUtils
      : null;
  const IDLE_DEBOUNCE_MS = TextUtils ? TextUtils.IDLE_DEBOUNCE_MS : 850;
  const FOCUS_SETTLE_MS = TextUtils ? TextUtils.FOCUS_SETTLE_MS : 250;
  const PASTE_SETTLE_MS = TextUtils ? TextUtils.PASTE_SETTLE_MS : 450;
  const HOVER_OPEN_DELAY_MS = TextUtils ? TextUtils.HOVER_OPEN_DELAY_MS : 160;
  const HOVER_CLOSE_DELAY_MS = TextUtils ? TextUtils.HOVER_CLOSE_DELAY_MS : 260;
  const MIN_FIELD_WIDTH = 120;
  const MIN_FIELD_HEIGHT = 20;
  const VIEWPORT_MARGIN = 12;
  const SINGLE_WORD_RE = TextUtils ? TextUtils.SINGLE_WORD_RE : /^[\p{L}\p{M}'’-]{2,64}$/u;
  const NON_TYPING_KEYS = new Set([
    "Shift",
    "Control",
    "Alt",
    "AltGraph",
    "Meta",
    "OS",
    "CapsLock",
    "NumLock",
    "ScrollLock",
    "Escape",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ContextMenu",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
  ]);

  let activeElement = null;
  let debounceTimer = null;
  let hoverOpenTimer = null;
  let hoverCloseTimer = null;
  let rafPositionId = null;
  let resizeObserver = null;
  let mutationObserver = null;

  let hostEl = null;
  let shadowRoot = null;
  let rootWrapEl = null;
  let underlineLayerEl = null;
  let pillEl = null;
  let popoverEl = null;
  let toastEl = null;
  let toastTimer = null;

  let currentIssues = [];
  let dismissedKeys = new Set();
  let sessionDictionaryWords = new Set();
  let prevParagraphs = null;
  let isTyping = false;
  let analysisSeq = 0;
  let lastPasteAt = 0;
  let isApplyingProgrammaticEdit = false;
  let isAnalyzing = false;
  let isHostDisabled = false;
  let isGoogleDocsMode = false;
  let gdocsAdapter = null;
  let popoverMode = null; // "pill" | "issue" | null
  let popoverAnchorRect = null;
  let popoverIssues = [];
  let lastTextNonEmpty = false;
  let rewriteState = {
    status: "idle", // "idle" | "loading" | "done" | "error"
    proposals: [],
    baseText: "",
    baseCharOffset: 0,
    message: "",
  };

  const SHADOW_STYLES = `
    :host {
      all: initial;
      position: fixed;
      inset: 0;
      pointer-events: none;
      z-index: 2147483647;
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Inter, sans-serif;
    }

    .gc-root {
      --gc-bg: rgba(255, 255, 255, 0.98);
      --gc-bg-subtle: #f8fafc;
      --gc-border: rgba(15, 23, 42, 0.12);
      --gc-text: #0f172a;
      --gc-muted: #64748b;
      --gc-shadow: 0 12px 32px rgba(15, 23, 42, 0.18), 0 2px 6px rgba(15, 23, 42, 0.08);
      --gc-ok: #16a34a;
      --gc-ok-hover: #15803d;
      --gc-err: #ef4444;
      --gc-err-hover: #dc2626;
      --gc-clarity: #2563eb;
      --gc-style: #7c3aed;
      --gc-btn-sec-bg: rgba(15, 23, 42, 0.05);
      --gc-btn-sec-hover: rgba(15, 23, 42, 0.1);
      --gc-btn-sec-text: #334155;
      --gc-divider: rgba(15, 23, 42, 0.08);
      position: fixed;
      inset: 0;
      pointer-events: none;
    }

    .gc-root.gc-dark {
      --gc-bg: rgba(28, 33, 40, 0.97);
      --gc-bg-subtle: rgba(255, 255, 255, 0.04);
      --gc-border: rgba(255, 255, 255, 0.13);
      --gc-text: #f1f5f9;
      --gc-muted: #94a3b8;
      --gc-shadow: 0 14px 36px rgba(0, 0, 0, 0.52), 0 2px 8px rgba(0, 0, 0, 0.35);
      --gc-ok: #22c55e;
      --gc-ok-hover: #16a34a;
      --gc-err: #f87171;
      --gc-err-hover: #ef4444;
      --gc-btn-sec-bg: rgba(255, 255, 255, 0.08);
      --gc-btn-sec-hover: rgba(255, 255, 255, 0.14);
      --gc-btn-sec-text: #e2e8f0;
      --gc-divider: rgba(255, 255, 255, 0.1);
    }

    .gc-underline-layer {
      position: fixed;
      pointer-events: none;
      overflow: hidden;
      z-index: 2147483645;
    }

    .gc-underline {
      position: absolute;
      pointer-events: auto;
      box-sizing: border-box;
      border-bottom: 2px solid var(--gc-err);
      border-radius: 1px;
      cursor: pointer;
      transition: background-color 120ms ease;
    }

    .gc-underline:hover {
      background-color: rgba(239, 68, 68, 0.12);
    }

    .gc-underline-clarity {
      border-bottom-color: var(--gc-clarity);
    }

    .gc-underline-clarity:hover {
      background-color: rgba(37, 99, 235, 0.12);
    }

    .gc-underline-style {
      border-bottom-color: var(--gc-style);
    }

    .gc-underline-style:hover {
      background-color: rgba(124, 58, 237, 0.12);
    }

    .gc-pill {
      position: fixed;
      z-index: 2147483646;
      pointer-events: auto;
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 4px;
      min-width: 24px;
      height: 24px;
      padding: 0 7px;
      border-radius: 999px;
      border: 1px solid rgba(255, 255, 255, 0.22);
      background: var(--gc-ok);
      color: #ffffff;
      font: 700 11.5px/1 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      box-shadow: 0 2px 8px rgba(0, 0, 0, 0.22);
      cursor: pointer;
      user-select: none;
      opacity: 0;
      transform: scale(0.88);
      transition:
        opacity 150ms ease,
        transform 150ms cubic-bezier(0.2, 0.8, 0.2, 1),
        background-color 180ms ease,
        box-shadow 150ms ease;
    }

    .gc-pill.gc-visible {
      opacity: 0.94;
      transform: scale(1);
    }

    .gc-pill.gc-visible:hover {
      opacity: 1;
      transform: scale(1.07);
      background: var(--gc-ok-hover);
      box-shadow: 0 4px 12px rgba(0, 0, 0, 0.28);
    }

    .gc-pill.gc-pill-issues {
      background: var(--gc-err);
    }

    .gc-pill.gc-pill-issues:hover {
      background: var(--gc-err-hover);
    }

    .gc-pill.gc-pill-busy {
      opacity: 0.78;
    }

    .gc-pill.gc-pill-typing {
      background: rgba(100, 116, 139, 0.76);
      opacity: 0.76;
    }

    .gc-pill.gc-pill-typing:hover {
      background: rgba(100, 116, 139, 0.9);
    }

    .gc-typing-dot {
      width: 6px;
      height: 6px;
      border-radius: 50%;
      background: rgba(255, 255, 255, 0.88);
      display: block;
    }

    .gc-pill svg {
      width: 12px;
      height: 12px;
      display: block;
      flex-shrink: 0;
    }

    .gc-spinner {
      width: 10px;
      height: 10px;
      border-radius: 50%;
      border: 2px solid rgba(255, 255, 255, 0.35);
      border-top-color: #ffffff;
      animation: gc-spin 0.7s linear infinite;
    }

    @keyframes gc-spin {
      to { transform: rotate(360deg); }
    }

    .gc-popover {
      position: fixed;
      z-index: 2147483647;
      pointer-events: auto;
      width: 304px;
      max-width: calc(100vw - 24px);
      max-height: min(340px, calc(100vh - 24px));
      overflow-y: auto;
      border-radius: 12px;
      border: 1px solid var(--gc-border);
      background: var(--gc-bg);
      color: var(--gc-text);
      box-shadow: var(--gc-shadow);
      backdrop-filter: blur(12px);
      -webkit-backdrop-filter: blur(12px);
      font: 400 13px/1.45 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      opacity: 0;
      transform: translateY(4px) scale(0.98);
      transition:
        opacity 140ms ease,
        transform 150ms cubic-bezier(0.2, 0.8, 0.2, 1);
    }

    .gc-popover.gc-open {
      opacity: 1;
      transform: translateY(0) scale(1);
    }

    .gc-popover[hidden],
    .gc-pill[hidden],
    .gc-underline-layer[hidden] {
      display: none !important;
    }

    .gc-popover-header {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
      padding: 10px 12px;
      border-bottom: 1px solid var(--gc-divider);
      background: var(--gc-bg-subtle);
      border-radius: 12px 12px 0 0;
    }

    .gc-popover-brand {
      display: inline-flex;
      align-items: center;
      gap: 7px;
      font-weight: 700;
      font-size: 12.5px;
      color: var(--gc-text);
      min-width: 0;
    }

    .gc-dot {
      width: 8px;
      height: 8px;
      border-radius: 50%;
      background: var(--gc-ok);
      flex-shrink: 0;
    }

    .gc-dot.gc-dot-err {
      background: var(--gc-err);
    }

    .gc-header-actions {
      display: inline-flex;
      align-items: center;
      gap: 4px;
      flex-shrink: 0;
    }

    .gc-icon-btn {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      height: 24px;
      padding: 0 7px;
      border-radius: 6px;
      border: none;
      background: transparent;
      color: var(--gc-muted);
      font-size: 11.5px;
      font-weight: 600;
      cursor: pointer;
      transition: background-color 120ms ease, color 120ms ease;
    }

    .gc-icon-btn:hover {
      background: var(--gc-btn-sec-hover);
      color: var(--gc-text);
    }

    .gc-popover-body {
      padding: 10px 12px 12px;
    }

    .gc-empty {
      display: flex;
      align-items: center;
      gap: 8px;
      color: var(--gc-muted);
      font-size: 12.5px;
      padding: 2px 0;
    }

    .gc-issue {
      padding: 9px 0;
      border-top: 1px solid var(--gc-divider);
    }

    .gc-issue:first-child {
      border-top: none;
      padding-top: 0;
    }

    .gc-issue:last-child {
      padding-bottom: 0;
    }

    .gc-issue-top {
      display: flex;
      align-items: center;
      gap: 6px;
      margin-bottom: 4px;
      flex-wrap: wrap;
    }

    .gc-badge-src {
      display: inline-block;
      padding: 1px 6px;
      border-radius: 999px;
      font-size: 10.5px;
      font-weight: 700;
      letter-spacing: 0.01em;
      background: var(--gc-btn-sec-bg);
      color: var(--gc-muted);
    }

    .gc-issue-title {
      font-weight: 600;
      font-size: 12.5px;
      color: var(--gc-text);
    }

    .gc-issue-desc {
      font-size: 12px;
      color: var(--gc-muted);
      margin-bottom: 8px;
    }

    .gc-issue-actions {
      display: flex;
      align-items: center;
      gap: 6px;
      flex-wrap: wrap;
    }

    .gc-btn-primary {
      padding: 5px 11px;
      border-radius: 7px;
      border: none;
      background: var(--gc-ok);
      color: #ffffff;
      font-weight: 600;
      font-size: 12.5px;
      cursor: pointer;
      transition: background-color 120ms ease, transform 100ms ease;
    }

    .gc-btn-primary:hover {
      background: var(--gc-ok-hover);
    }

    .gc-btn-primary:active {
      transform: scale(0.97);
    }

    .gc-btn-secondary {
      padding: 5px 10px;
      border-radius: 7px;
      border: 1px solid var(--gc-border);
      background: var(--gc-btn-sec-bg);
      color: var(--gc-btn-sec-text);
      font-weight: 500;
      font-size: 12px;
      cursor: pointer;
      transition: background-color 120ms ease;
    }

    .gc-btn-secondary:hover {
      background: var(--gc-btn-sec-hover);
    }

    .gc-toast {
      position: fixed;
      z-index: 2147483647;
      pointer-events: none;
      max-width: min(320px, calc(100vw - 24px));
      padding: 7px 12px;
      border-radius: 9px;
      border: 1px solid var(--gc-border);
      background: var(--gc-bg);
      color: var(--gc-text);
      box-shadow: var(--gc-shadow);
      backdrop-filter: blur(10px);
      -webkit-backdrop-filter: blur(10px);
      font: 600 12px/1.35 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      opacity: 0;
      transform: translateY(4px);
      transition: opacity 140ms ease, transform 150ms cubic-bezier(0.2, 0.8, 0.2, 1);
    }

    .gc-toast.gc-open {
      opacity: 1;
      transform: translateY(0);
    }

    .gc-toast[hidden] {
      display: none !important;
    }

    .gc-inline-toast {
      margin-bottom: 8px;
      padding: 6px 9px;
      border-radius: 7px;
      border: 1px solid rgba(22, 163, 74, 0.28);
      background: rgba(22, 163, 74, 0.11);
      color: var(--gc-ok);
      font-size: 11.5px;
      font-weight: 600;
      line-height: 1.35;
    }

    .gc-gdocs-status {
      font-size: 11.5px;
      color: var(--gc-muted);
      margin-bottom: 8px;
      line-height: 1.4;
    }

    .gc-issue-snippet {
      display: inline-block;
      max-width: 100%;
      padding: 1px 6px;
      border-radius: 5px;
      background: rgba(239, 68, 68, 0.1);
      color: var(--gc-err);
      font-size: 11.5px;
      font-weight: 600;
      text-decoration: line-through;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    .gc-gdocs-footer,
    .gc-popover-footer {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 6px;
      margin-top: 10px;
      padding-top: 9px;
      border-top: 1px solid var(--gc-divider);
      flex-wrap: wrap;
    }

    .gc-btn-dict {
      padding: 5px 9px;
      border-radius: 7px;
      border: 1px solid var(--gc-border);
      background: var(--gc-btn-sec-bg);
      color: var(--gc-btn-sec-text);
      font-weight: 500;
      font-size: 11.5px;
      cursor: pointer;
      transition: background-color 120ms ease, color 120ms ease;
    }

    .gc-btn-dict:hover {
      background: var(--gc-btn-sec-hover);
      color: var(--gc-text);
    }

    .gc-btn-rewrite {
      display: inline-flex;
      align-items: center;
      gap: 5px;
      padding: 5px 10px;
      border-radius: 7px;
      border: 1px solid rgba(124, 58, 237, 0.28);
      background: rgba(124, 58, 237, 0.1);
      color: var(--gc-style);
      font-weight: 600;
      font-size: 12px;
      cursor: pointer;
      transition: background-color 120ms ease, border-color 120ms ease;
    }

    .gc-root.gc-dark .gc-btn-rewrite {
      color: #c4b5fd;
      border-color: rgba(196, 181, 253, 0.28);
      background: rgba(124, 58, 237, 0.2);
    }

    .gc-btn-rewrite:hover:not(:disabled) {
      background: rgba(124, 58, 237, 0.18);
      border-color: rgba(124, 58, 237, 0.45);
    }

    .gc-btn-rewrite:disabled {
      opacity: 0.6;
      cursor: wait;
    }

    .gc-rewrite-section {
      margin-top: 10px;
      padding-top: 9px;
      border-top: 1px solid var(--gc-divider);
    }

    .gc-rewrite-loading {
      display: flex;
      align-items: center;
      gap: 7px;
      font-size: 12px;
      color: var(--gc-muted);
    }

    .gc-rewrite-spinner {
      width: 11px;
      height: 11px;
      border-radius: 50%;
      border: 2px solid var(--gc-border);
      border-top-color: var(--gc-style);
      animation: gc-spin 0.7s linear infinite;
      flex-shrink: 0;
    }

    .gc-rewrite-empty {
      padding: 6px 9px;
      border-radius: 7px;
      background: rgba(22, 163, 74, 0.1);
      border: 1px solid rgba(22, 163, 74, 0.22);
      color: var(--gc-ok);
      font-size: 12px;
      font-weight: 600;
    }

    .gc-rewrite-error {
      font-size: 12px;
      color: var(--gc-muted);
    }

    .gc-rewrite-card {
      padding: 8px 9px;
      margin-top: 6px;
      border-radius: 8px;
      border: 1px solid var(--gc-border);
      background: var(--gc-bg-subtle);
    }

    .gc-rewrite-card:first-child {
      margin-top: 0;
    }

    .gc-rewrite-card-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 6px;
      margin-bottom: 5px;
    }

    .gc-rewrite-savings {
      padding: 1px 6px;
      border-radius: 999px;
      background: rgba(22, 163, 74, 0.12);
      color: var(--gc-ok);
      font-size: 10.5px;
      font-weight: 700;
    }

    .gc-rewrite-orig {
      font-size: 11.5px;
      color: var(--gc-muted);
      text-decoration: line-through;
      margin-bottom: 4px;
      word-break: break-word;
    }

    .gc-rewrite-next {
      font-size: 12.5px;
      font-weight: 600;
      color: var(--gc-text);
      margin-bottom: 5px;
      word-break: break-word;
    }

    .gc-rewrite-reason {
      font-size: 11.5px;
      color: var(--gc-muted);
      margin-bottom: 7px;
    }
  `;

  function sendMsg(msg) {
    try {
      if (isFirefox) {
        return api.runtime.sendMessage(msg);
      }
      return new Promise((resolve) => {
        api.runtime.sendMessage(msg, (reply) => {
          if (api.runtime.lastError) {
            resolve(null);
            return;
          }
          resolve(reply);
        });
      });
    } catch (_err) {
      return Promise.resolve(null);
    }
  }

  const ELIGIBLE_INPUT_TYPES = new Set(["text", "email", "url"]);

  function isEditableCandidate(el) {
    if (!el || el.nodeType !== Node.ELEMENT_NODE) {
      return false;
    }
    if (el.tagName === "GRAMMARCRAFT-OVERLAY") {
      return false;
    }
    if (el.tagName === "TEXTAREA") {
      return !el.readOnly && !el.disabled;
    }
    if (el.tagName === "INPUT") {
      const type = (el.type || "text").toLowerCase();
      return ELIGIBLE_INPUT_TYPES.has(type) && !el.readOnly && !el.disabled;
    }
    if (el.isContentEditable === true) {
      return true;
    }
    const ce = el.getAttribute && el.getAttribute("contenteditable");
    if (ce === "" || ce === "true" || ce === "plaintext-only") {
      return true;
    }
    return false;
  }

  function resolveEditableRoot(node) {
    let cur = node && node.nodeType === Node.TEXT_NODE ? node.parentElement : node;
    if (!cur || cur.nodeType !== Node.ELEMENT_NODE) {
      return null;
    }
    if (cur.tagName === "TEXTAREA" || cur.tagName === "INPUT") {
      return isEditableCandidate(cur) ? cur : null;
    }
    if (!isEditableCandidate(cur)) {
      return null;
    }
    // Walk up to the outermost contenteditable root (WhatsApp Lexical, Discord Slate, Gmail, Notion).
    let root = cur;
    while (root.parentElement && root.parentElement.isContentEditable === true) {
      root = root.parentElement;
    }
    return root;
  }

  function findEditableFromEvent(event) {
    if (!event) {
      return null;
    }
    const path = typeof event.composedPath === "function" ? event.composedPath() : [event.target];
    for (const node of path) {
      if (node === hostEl || node === shadowRoot) {
        return null;
      }
      const root = resolveEditableRoot(node);
      if (root) {
        return root;
      }
    }
    return null;
  }

  function getDeepActiveElement(doc = document) {
    let cur = doc.activeElement;
    while (cur && cur.shadowRoot && cur.shadowRoot.activeElement) {
      cur = cur.shadowRoot.activeElement;
    }
    return cur;
  }

  function getElementText(el) {
    if (!el) {
      return "";
    }
    if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
      return el.value || "";
    }
    return (el.innerText || el.textContent || "").replace(/\u00a0/g, " ");
  }

  function utf8ByteToCharIndex(text, byteIndex) {
    if (TextUtils && typeof TextUtils.utf8ByteToCharIndex === "function") {
      return TextUtils.utf8ByteToCharIndex(text, byteIndex);
    }
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(text);
    const clamped = Math.max(0, Math.min(bytes.length, byteIndex));
    return decoder.decode(bytes.slice(0, clamped)).length;
  }

  function applyUtf8ByteReplacement(text, byteStart, byteEnd, replacement) {
    if (TextUtils && typeof TextUtils.applyUtf8ByteReplacement === "function") {
      return TextUtils.applyUtf8ByteReplacement(text, byteStart, byteEnd, replacement);
    }
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(text);
    const before = decoder.decode(bytes.slice(0, byteStart));
    const after = decoder.decode(bytes.slice(byteEnd));
    return `${before}${replacement}${after}`;
  }

  // Maps a character span [charStart, charEnd] across ALL text nodes of a contenteditable root.
  function buildContentEditableRange(root, text, charStart, charEnd) {
    if (!root || charStart >= charEnd || charStart < 0) {
      return null;
    }
    const needle = text.slice(charStart, charEnd);
    if (!needle) {
      return null;
    }

    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const segments = [];
    let flat = "";
    let node;
    while ((node = walker.nextNode())) {
      const raw = (node.nodeValue || "").replace(/\u00a0/g, " ");
      if (!raw.length) {
        continue;
      }
      segments.push({ node, start: flat.length, end: flat.length + raw.length });
      flat += raw;
    }
    if (!segments.length) {
      return null;
    }

    // Prefer exact position match if text matches directly; otherwise find nearest occurrence of needle.
    let matchStart = -1;
    if (flat.slice(charStart, charEnd) === needle) {
      matchStart = charStart;
    } else {
      const searchFrom = Math.max(0, charStart - 24);
      const idx = flat.indexOf(needle, searchFrom);
      if (idx !== -1 && Math.abs(idx - charStart) <= 64) {
        matchStart = idx;
      } else {
        const firstIdx = flat.indexOf(needle);
        if (firstIdx !== -1) {
          matchStart = firstIdx;
        }
      }
    }
    if (matchStart === -1) {
      return null;
    }
    const matchEnd = matchStart + needle.length;

    let startNode = null;
    let startOffset = 0;
    let endNode = null;
    let endOffset = 0;

    for (const seg of segments) {
      if (!startNode && matchStart >= seg.start && matchStart < seg.end) {
        startNode = seg.node;
        startOffset = matchStart - seg.start;
      }
      if (matchEnd > seg.start && matchEnd <= seg.end) {
        endNode = seg.node;
        endOffset = matchEnd - seg.start;
        break;
      }
    }
    if (!startNode || !endNode) {
      return null;
    }
    try {
      const range = document.createRange();
      range.setStart(startNode, startOffset);
      range.setEnd(endNode, endOffset);
      return range;
    } catch (_err) {
      return null;
    }
  }

  function setInputOrTextareaValue(el, nextText, caretPos = null) {
    const proto =
      el.tagName === "TEXTAREA"
        ? window.HTMLTextAreaElement.prototype
        : window.HTMLInputElement.prototype;
    const descriptor = Object.getOwnPropertyDescriptor(proto, "value");
    if (descriptor && descriptor.set) {
      descriptor.set.call(el, nextText);
    } else {
      el.value = nextText;
    }
    if (typeof caretPos === "number" && typeof el.setSelectionRange === "function") {
      try {
        el.setSelectionRange(caretPos, caretPos);
      } catch (_err) {
        // Some input types (e.g. email) disallow setSelectionRange.
      }
    }
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function runProgrammaticEdit(fn) {
    isApplyingProgrammaticEdit = true;
    try {
      return fn();
    } finally {
      isApplyingProgrammaticEdit = false;
    }
  }

  function replaceSingleIssue(el, issue, replacement) {
    return runProgrammaticEdit(() => {
      const text = getElementText(el);
      const charStart = utf8ByteToCharIndex(text, issue.start);
      const charEnd = utf8ByteToCharIndex(text, issue.end);

      if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
        const updated = applyUtf8ByteReplacement(text, issue.start, issue.end, replacement);
        setInputOrTextareaValue(el, updated, charStart + replacement.length);
        return;
      }

      // Surgical Range edit preserves formatting, mentions, emojis, and undo history in Lexical/Slate/Gmail.
      el.focus();
      const range = buildContentEditableRange(el, text, charStart, charEnd);
      const sel = window.getSelection();
      if (range && sel) {
        sel.removeAllRanges();
        sel.addRange(range);
        if (document.execCommand && document.execCommand("insertText", false, replacement)) {
          return;
        }
      }

      const updated = applyUtf8ByteReplacement(text, issue.start, issue.end, replacement);
      if (sel) {
        sel.selectAllChildren(el);
        if (document.execCommand && document.execCommand("insertText", false, updated)) {
          return;
        }
      }
      el.innerText = updated;
      el.dispatchEvent(
        new InputEvent("input", {
          bubbles: true,
          inputType: "insertText",
          data: updated,
        })
      );
    });
  }

  function applyAllFixesInElement(el, issues) {
    return runProgrammaticEdit(() => {
      const sorted = [...issues]
        .filter((i) => Array.isArray(i.replacements) && i.replacements.length > 0)
        .sort((a, b) => b.start - a.start);
      let lastStart = Infinity;
      const actionable = [];
      for (const issue of sorted) {
        if (issue.end > lastStart) {
          continue;
        }
        actionable.push(issue);
        lastStart = issue.start;
      }
      if (!actionable.length) {
        return;
      }

      if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
        let updated = getElementText(el);
        for (const issue of actionable) {
          updated = applyUtf8ByteReplacement(updated, issue.start, issue.end, issue.replacements[0]);
        }
        setInputOrTextareaValue(el, updated);
        return;
      }

      // Apply in reverse offset order surgically so earlier ranges stay valid.
      for (const issue of actionable) {
        replaceSingleIssue(el, issue, issue.replacements[0]);
      }
    });
  }

  function isNonTypingKeyEvent(event) {
    if (!event) {
      return true;
    }
    const key = String(event.key || "");
    if (!key || NON_TYPING_KEYS.has(key)) {
      return true;
    }
    if ((event.ctrlKey || event.metaKey) && !event.altKey) {
      const lower = key.toLowerCase();
      if (
        lower !== "v" &&
        lower !== "x" &&
        lower !== "z" &&
        lower !== "y" &&
        key !== "Backspace" &&
        key !== "Delete"
      ) {
        return true;
      }
    }
    return false;
  }

  function getIssueSnippet(text, issue) {
    if (!text || !issue) {
      return "";
    }
    if (
      typeof issue.char_start === "number" &&
      typeof issue.char_end === "number" &&
      issue.char_start >= 0 &&
      issue.char_end > issue.char_start &&
      issue.char_end <= text.length
    ) {
      return text.slice(issue.char_start, issue.char_end).trim();
    }
    if (
      typeof issue.start === "number" &&
      typeof issue.end === "number" &&
      issue.end > issue.start
    ) {
      const cStart = utf8ByteToCharIndex(text, issue.start);
      const cEnd = utf8ByteToCharIndex(text, issue.end);
      if (cEnd > cStart) {
        return text.slice(cStart, cEnd).trim();
      }
    }
    return "";
  }

  function isSingleWordSnippet(snippet) {
    if (TextUtils && typeof TextUtils.isSingleWordSnippet === "function") {
      return TextUtils.isSingleWordSnippet(snippet);
    }
    return typeof snippet === "string" && SINGLE_WORD_RE.test(snippet.trim());
  }

  function resetRewriteState() {
    rewriteState = {
      status: "idle",
      proposals: [],
      baseText: "",
      baseCharOffset: 0,
      message: "",
    };
  }

  function clearUnderlinesWhileTyping() {
    if (underlineLayerEl) {
      underlineLayerEl.innerHTML = "";
      underlineLayerEl.hidden = true;
    }
  }

  function filterIssuesAgainstSessionDict(issues, text) {
    if (!Array.isArray(issues) || issues.length === 0 || sessionDictionaryWords.size === 0) {
      return issues || [];
    }
    return issues.filter((item) => {
      const snippet = getIssueSnippet(text, item).toLowerCase();
      return !snippet || !sessionDictionaryWords.has(snippet);
    });
  }

  async function addWordToPersonalDictionary(word, textForFiltering) {
    const clean = String(word || "").trim();
    const normalized = clean.toLowerCase();
    if (!normalized) {
      return;
    }
    sessionDictionaryWords.add(normalized);
    currentIssues = currentIssues.filter((item) => {
      const itemSnippet = getIssueSnippet(textForFiltering, item).toLowerCase();
      return itemSnippet !== normalized;
    });
    popoverIssues = currentIssues;
    closePopover();
    if (!isGoogleDocsMode) {
      renderUnderlines();
    }
    renderPill();
    showFloatingToast(`"${clean}" adicionada ao dicionário`);
    await sendMsg({
      type: "addDictionaryWord",
      action: "addDictionaryWord",
      word: clean,
    });
  }

  function extractRewriteTargetFromElement(el) {
    const fullText = getElementText(el);
    if (!fullText || fullText.trim().length < 2) {
      return { text: "", baseCharOffset: 0 };
    }
    if (fullText.length <= 4000) {
      return { text: fullText, baseCharOffset: 0 };
    }
    // For very long fields, isolate the paragraph around the focused issue (or tail).
    let anchorChar = fullText.length;
    if (popoverIssues && popoverIssues.length === 1) {
      const issue = popoverIssues[0];
      if (typeof issue.char_start === "number") {
        anchorChar = Math.max(0, Math.min(fullText.length, issue.char_start));
      } else if (typeof issue.start === "number") {
        anchorChar = utf8ByteToCharIndex(fullText, issue.start);
      }
    }
    const prevNl = fullText.lastIndexOf("\n", Math.max(0, anchorChar - 1));
    const start = prevNl === -1 ? 0 : prevNl + 1;
    const nextNl = fullText.indexOf("\n", anchorChar);
    const end = nextNl === -1 ? fullText.length : nextNl;
    const slice = fullText.slice(start, end);
    if (slice.trim().length >= 2) {
      return { text: slice, baseCharOffset: start };
    }
    const tailStart = Math.max(0, fullText.length - 4000);
    return { text: fullText.slice(tailStart), baseCharOffset: tailStart };
  }

  function applyRewriteProposalInElement(el, baseText, proposal, baseCharOffset = 0) {
    if (!el || !proposal || typeof proposal.rewritten !== "string") {
      return false;
    }
    const currentText = getElementText(el);
    let charStart =
      typeof proposal.char_start === "number" ? proposal.char_start + baseCharOffset : -1;
    let charEnd =
      typeof proposal.char_end === "number" ? proposal.char_end + baseCharOffset : -1;

    if (
      (charStart < 0 || charEnd <= charStart || charEnd > currentText.length) &&
      typeof proposal.start === "number" &&
      typeof proposal.end === "number" &&
      proposal.end > proposal.start
    ) {
      const localStart = utf8ByteToCharIndex(baseText, proposal.start);
      const localEnd = utf8ByteToCharIndex(baseText, proposal.end);
      charStart = localStart + baseCharOffset;
      charEnd = localEnd + baseCharOffset;
    }

    if (
      proposal.original &&
      (charStart < 0 ||
        charEnd <= charStart ||
        charEnd > currentText.length ||
        currentText.slice(charStart, charEnd) !== proposal.original)
    ) {
      const searchFrom = Math.max(0, (charStart >= 0 ? charStart : baseCharOffset) - 32);
      let idx = currentText.indexOf(proposal.original, searchFrom);
      if (idx === -1) {
        idx = currentText.indexOf(proposal.original);
      }
      if (idx !== -1) {
        charStart = idx;
        charEnd = idx + proposal.original.length;
      }
    }

    if (charStart < 0 || charEnd <= charStart || charEnd > currentText.length) {
      return false;
    }

    const replacement = proposal.rewritten;
    return runProgrammaticEdit(() => {
      if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
        const updated =
          currentText.slice(0, charStart) + replacement + currentText.slice(charEnd);
        setInputOrTextareaValue(el, updated, charStart + replacement.length);
        return true;
      }

      el.focus();
      const range = buildContentEditableRange(el, currentText, charStart, charEnd);
      const sel = window.getSelection();
      if (range && sel) {
        sel.removeAllRanges();
        sel.addRange(range);
        if (document.execCommand && document.execCommand("insertText", false, replacement)) {
          return true;
        }
      }
      const updated =
        currentText.slice(0, charStart) + replacement + currentText.slice(charEnd);
      if (sel) {
        sel.selectAllChildren(el);
        if (document.execCommand && document.execCommand("insertText", false, updated)) {
          return true;
        }
      }
      el.innerText = updated;
      el.dispatchEvent(
        new InputEvent("input", {
          bubbles: true,
          inputType: "insertText",
          data: updated,
        })
      );
      return true;
    });
  }

  async function requestSentenceRewrite(targetText, baseCharOffset = 0) {
    const clean = String(targetText || "");
    if (clean.trim().length < 2) {
      rewriteState = {
        status: "done",
        proposals: [],
        baseText: clean,
        baseCharOffset,
        message: "Digite uma frase para melhorar a clareza.",
      };
      renderPopoverContent();
      positionUi();
      return;
    }
    const reqSeq = analysisSeq;
    rewriteState = {
      status: "loading",
      proposals: [],
      baseText: clean,
      baseCharOffset,
      message: "",
    };
    renderPopoverContent();
    positionUi();

    const res = await sendMsg({
      type: "rewrite",
      action: "rewrite",
      text: clean,
    });
    if (!popoverEl || popoverEl.hidden || isTyping || reqSeq !== analysisSeq) {
      return;
    }
    if (!res || !res.ok) {
      rewriteState = {
        status: "error",
        proposals: [],
        baseText: clean,
        baseCharOffset,
        message: (res && res.error) || "Não foi possível gerar sugestão de reescrita.",
      };
    } else {
      const proposals = Array.isArray(res.proposals) ? res.proposals : [];
      rewriteState = {
        status: "done",
        proposals,
        baseText: clean,
        baseCharOffset,
        message: proposals.length === 0 ? "Frase já está clara e concisa!" : "",
      };
    }
    renderPopoverContent();
    positionUi();
  }

  function renderRewriteSection(bodyEl, onApplyProposal) {
    if (!rewriteState || rewriteState.status === "idle") {
      return;
    }
    const section = document.createElement("div");
    section.className = "gc-rewrite-section";

    if (rewriteState.status === "loading") {
      const loading = document.createElement("div");
      loading.className = "gc-rewrite-loading";
      const spin = document.createElement("span");
      spin.className = "gc-rewrite-spinner";
      loading.appendChild(spin);
      const txt = document.createElement("span");
      txt.textContent = "Analisando clareza da frase…";
      loading.appendChild(txt);
      section.appendChild(loading);
      bodyEl.appendChild(section);
      return;
    }

    if (rewriteState.status === "error") {
      const errEl = document.createElement("div");
      errEl.className = "gc-rewrite-error";
      errEl.textContent = rewriteState.message || "Não foi possível melhorar a frase.";
      section.appendChild(errEl);
      bodyEl.appendChild(section);
      return;
    }

    if (!rewriteState.proposals.length) {
      const empty = document.createElement("div");
      empty.className = "gc-rewrite-empty";
      empty.textContent = rewriteState.message || "Frase já está clara e concisa!";
      section.appendChild(empty);
      bodyEl.appendChild(section);
      return;
    }

    for (const proposal of rewriteState.proposals.slice(0, 3)) {
      const card = document.createElement("div");
      card.className = "gc-rewrite-card";

      const head = document.createElement("div");
      head.className = "gc-rewrite-card-head";
      const badge = document.createElement("span");
      badge.className = "gc-badge-src";
      badge.textContent = "✨ Melhorar frase";
      head.appendChild(badge);

      if (typeof proposal.savings_chars === "number" && proposal.savings_chars > 0) {
        const savings = document.createElement("span");
        savings.className = "gc-rewrite-savings";
        savings.textContent = `-${proposal.savings_chars} caracteres`;
        head.appendChild(savings);
      }
      card.appendChild(head);

      if (proposal.original) {
        const orig = document.createElement("div");
        orig.className = "gc-rewrite-orig";
        orig.textContent = proposal.original;
        card.appendChild(orig);
      }

      const next = document.createElement("div");
      next.className = "gc-rewrite-next";
      next.textContent = proposal.rewritten;
      card.appendChild(next);

      if (proposal.reason) {
        const reason = document.createElement("div");
        reason.className = "gc-rewrite-reason";
        reason.textContent = proposal.reason;
        card.appendChild(reason);
      }

      const actions = document.createElement("div");
      actions.className = "gc-issue-actions";

      const applyBtn = document.createElement("button");
      applyBtn.type = "button";
      applyBtn.className = "gc-btn-primary";
      applyBtn.textContent = "Aplicar";
      applyBtn.addEventListener("click", () => {
        onApplyProposal(proposal, rewriteState.baseText, rewriteState.baseCharOffset);
      });
      actions.appendChild(applyBtn);

      card.appendChild(actions);
      section.appendChild(card);
    }

    bodyEl.appendChild(section);
  }

  function parseRgba(colorStr) {
    if (!colorStr || colorStr === "transparent") {
      return null;
    }
    const m = colorStr.match(/rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)/);
    if (!m) {
      return null;
    }
    const a = m[4] === undefined ? 1 : parseFloat(m[4]);
    if (a < 0.08) {
      return null;
    }
    return { r: parseFloat(m[1]), g: parseFloat(m[2]), b: parseFloat(m[3]), a };
  }

  function detectDarkTheme(el) {
    let cur = el;
    for (let depth = 0; cur && depth < 12; depth += 1) {
      try {
        const bg = parseRgba(window.getComputedStyle(cur).backgroundColor);
        if (bg) {
          const lum = 0.299 * bg.r + 0.587 * bg.g + 0.114 * bg.b;
          return lum < 140;
        }
      } catch (_err) {
        break;
      }
      cur = cur.parentElement;
    }
    return Boolean(window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches);
  }

  function ensureUi() {
    if (hostEl && hostEl.isConnected) {
      return;
    }
    hostEl = document.createElement("grammarcraft-overlay");
    shadowRoot = hostEl.attachShadow({ mode: "open" });

    const styleEl = document.createElement("style");
    styleEl.textContent = SHADOW_STYLES;
    shadowRoot.appendChild(styleEl);

    rootWrapEl = document.createElement("div");
    rootWrapEl.className = "gc-root";
    shadowRoot.appendChild(rootWrapEl);

    underlineLayerEl = document.createElement("div");
    underlineLayerEl.className = "gc-underline-layer";
    underlineLayerEl.hidden = true;
    rootWrapEl.appendChild(underlineLayerEl);

    pillEl = document.createElement("button");
    pillEl.type = "button";
    pillEl.className = "gc-pill";
    pillEl.hidden = true;
    // Prevent focus theft when clicking the badge inside chat/rich editors.
    pillEl.addEventListener("mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    pillEl.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      if (!popoverEl) {
        return;
      }
      if (!popoverEl.hidden && popoverMode === "pill") {
        closePopover();
        return;
      }
      openPopover(currentIssues, pillEl.getBoundingClientRect(), "pill");
    });
    rootWrapEl.appendChild(pillEl);

    popoverEl = document.createElement("div");
    popoverEl.className = "gc-popover";
    popoverEl.hidden = true;
    popoverEl.addEventListener("mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    popoverEl.addEventListener("mouseenter", () => {
      clearTimeout(hoverCloseTimer);
    });
    popoverEl.addEventListener("mouseleave", () => {
      if (popoverMode === "issue") {
        scheduleHoverClose();
      }
    });
    rootWrapEl.appendChild(popoverEl);

    toastEl = document.createElement("div");
    toastEl.className = "gc-toast";
    toastEl.setAttribute("role", "status");
    toastEl.setAttribute("aria-live", "polite");
    toastEl.hidden = true;
    rootWrapEl.appendChild(toastEl);

    (document.documentElement || document.body).appendChild(hostEl);
  }

  function closePopover() {
    clearTimeout(hoverOpenTimer);
    clearTimeout(hoverCloseTimer);
    popoverMode = null;
    popoverAnchorRect = null;
    resetRewriteState();
    if (popoverEl) {
      popoverEl.classList.remove("gc-open");
      popoverEl.hidden = true;
    }
  }

  function scheduleHoverClose() {
    clearTimeout(hoverCloseTimer);
    hoverCloseTimer = setTimeout(() => {
      if (popoverMode === "issue") {
        closePopover();
      }
    }, HOVER_CLOSE_DELAY_MS);
  }

  function isRectVisibleInViewport(rect) {
    if (!rect || rect.width < MIN_FIELD_WIDTH || rect.height < MIN_FIELD_HEIGHT) {
      return false;
    }
    return (
      rect.bottom > 4 &&
      rect.top < window.innerHeight - 4 &&
      rect.right > 4 &&
      rect.left < window.innerWidth - 4
    );
  }

  function computePillCoords(rect, pillW, pillH) {
    const visTop = Math.max(VIEWPORT_MARGIN, rect.top);
    const visBottom = Math.min(window.innerHeight - VIEWPORT_MARGIN, rect.bottom);
    const visHeight = Math.max(0, visBottom - visTop);

    // Single-line / compact composer (WhatsApp, Slack, Discord): vertically centered cleanly.
    // Multi-line field (textarea, Gmail, docs): anchored neatly to the bottom-right corner.
    let top;
    if (rect.height <= 56 || visHeight <= 56) {
      top = rect.top + (rect.height - pillH) / 2;
    } else {
      top = visBottom - pillH - 8;
    }
    const left = rect.right - pillW - 10;

    return {
      top: Math.round(Math.max(VIEWPORT_MARGIN, Math.min(window.innerHeight - pillH - VIEWPORT_MARGIN, top))),
      left: Math.round(Math.max(VIEWPORT_MARGIN, Math.min(window.innerWidth - pillW - VIEWPORT_MARGIN, left))),
    };
  }

  function computePopoverCoords(anchor, popW, popH, alignRight) {
    const gap = 8;
    const spaceBelow = window.innerHeight - anchor.bottom - VIEWPORT_MARGIN;
    const spaceAbove = anchor.top - VIEWPORT_MARGIN;

    let top;
    if (spaceBelow >= popH + gap || spaceBelow >= spaceAbove) {
      top = anchor.bottom + gap;
    } else {
      top = anchor.top - popH - gap;
    }
    top = Math.max(VIEWPORT_MARGIN, Math.min(window.innerHeight - popH - VIEWPORT_MARGIN, top));

    let left = alignRight ? anchor.right - popW : anchor.left;
    left = Math.max(VIEWPORT_MARGIN, Math.min(window.innerWidth - popW - VIEWPORT_MARGIN, left));

    return { top: Math.round(top), left: Math.round(left) };
  }

  function positionUi() {
    if (isGoogleDocsMode && gdocsAdapter) {
      gdocsAdapter.positionUi();
      return;
    }
    if (!activeElement || !activeElement.isConnected || !pillEl || isHostDisabled) {
      hideAllOverlay();
      return;
    }
    const rect = activeElement.getBoundingClientRect();
    const shouldShowPill =
      isRectVisibleInViewport(rect) && (lastTextNonEmpty || currentIssues.length > 0);

    if (!shouldShowPill) {
      pillEl.classList.remove("gc-visible");
      pillEl.hidden = true;
      if (underlineLayerEl) {
        underlineLayerEl.hidden = true;
      }
      closePopover();
      return;
    }

    if (rootWrapEl) {
      rootWrapEl.classList.toggle("gc-dark", detectDarkTheme(activeElement));
    }

    pillEl.hidden = false;
    const pillW = pillEl.offsetWidth || 26;
    const pillH = pillEl.offsetHeight || 24;
    const pillPos = computePillCoords(rect, pillW, pillH);
    pillEl.style.top = `${pillPos.top}px`;
    pillEl.style.left = `${pillPos.left}px`;
    requestAnimationFrame(() => {
      if (pillEl && !pillEl.hidden) {
        pillEl.classList.add("gc-visible");
      }
    });

    if (popoverEl && !popoverEl.hidden) {
      const anchor =
        popoverMode === "pill"
          ? pillEl.getBoundingClientRect()
          : popoverAnchorRect || pillEl.getBoundingClientRect();
      const popW = popoverEl.offsetWidth || 304;
      const popH = popoverEl.offsetHeight || 160;
      const pos = computePopoverCoords(anchor, popW, popH, popoverMode === "pill");
      popoverEl.style.top = `${pos.top}px`;
      popoverEl.style.left = `${pos.left}px`;
    }
  }

  function scheduleReposition(withUnderlines = false) {
    if (rafPositionId !== null) {
      return;
    }
    rafPositionId = requestAnimationFrame(() => {
      rafPositionId = null;
      if (withUnderlines) {
        renderUnderlines();
      }
      positionUi();
    });
  }

  function hideAllOverlay() {
    if (pillEl) {
      pillEl.classList.remove("gc-visible");
      pillEl.hidden = true;
    }
    if (underlineLayerEl) {
      underlineLayerEl.hidden = true;
    }
    if (toastEl) {
      clearTimeout(toastTimer);
      toastEl.classList.remove("gc-open");
      toastEl.hidden = true;
    }
    closePopover();
  }

  function underlineClass(category) {
    const cat = String(category || "").toLowerCase();
    if (cat.includes("clarity")) {
      return "gc-underline gc-underline-clarity";
    }
    if (cat.includes("style") || cat.includes("tone")) {
      return "gc-underline gc-underline-style";
    }
    return "gc-underline";
  }

  function addMark(layerRect, r, issue) {
    if (r.width <= 0 || r.height <= 0) {
      return;
    }
    // Skip marks completely outside the visible editor box.
    if (
      r.bottom < layerRect.top ||
      r.top > layerRect.bottom ||
      r.right < layerRect.left ||
      r.left > layerRect.right
    ) {
      return;
    }
    const mark = document.createElement("span");
    mark.className = underlineClass(issue.category);
    mark.style.left = `${Math.round(r.left - layerRect.left)}px`;
    mark.style.top = `${Math.round(r.top - layerRect.top)}px`;
    mark.style.width = `${Math.round(r.width)}px`;
    mark.style.height = `${Math.round(r.height)}px`;

    mark.addEventListener("mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    mark.addEventListener("mouseenter", () => {
      clearTimeout(hoverCloseTimer);
      clearTimeout(hoverOpenTimer);
      hoverOpenTimer = setTimeout(() => {
        openPopover([issue], mark.getBoundingClientRect(), "issue");
      }, HOVER_OPEN_DELAY_MS);
    });
    mark.addEventListener("mouseleave", () => {
      clearTimeout(hoverOpenTimer);
      scheduleHoverClose();
    });
    mark.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      clearTimeout(hoverOpenTimer);
      clearTimeout(hoverCloseTimer);
      openPopover([issue], mark.getBoundingClientRect(), "issue");
    });
    underlineLayerEl.appendChild(mark);
  }

  function renderUnderlines() {
    ensureUi();
    underlineLayerEl.innerHTML = "";
    if (
      isTyping ||
      !activeElement ||
      !activeElement.isConnected ||
      currentIssues.length === 0 ||
      isHostDisabled
    ) {
      underlineLayerEl.hidden = true;
      return;
    }

    const rect = activeElement.getBoundingClientRect();
    if (!isRectVisibleInViewport(rect)) {
      underlineLayerEl.hidden = true;
      return;
    }

    underlineLayerEl.style.top = `${Math.round(rect.top)}px`;
    underlineLayerEl.style.left = `${Math.round(rect.left)}px`;
    underlineLayerEl.style.width = `${Math.round(rect.width)}px`;
    underlineLayerEl.style.height = `${Math.round(rect.height)}px`;
    underlineLayerEl.hidden = false;

    const text = getElementText(activeElement);
    if (activeElement.isContentEditable) {
      for (const issue of currentIssues.slice(0, 16)) {
        const cStart = utf8ByteToCharIndex(text, issue.start);
        const cEnd = utf8ByteToCharIndex(text, issue.end);
        const range = buildContentEditableRange(activeElement, text, cStart, cEnd);
        if (!range) {
          continue;
        }
        for (const r of range.getClientRects()) {
          addMark(rect, r, issue);
        }
      }
      return;
    }

    if (activeElement.tagName !== "TEXTAREA" && activeElement.tagName !== "INPUT") {
      return;
    }
    const style = window.getComputedStyle(activeElement);
    const mirror = document.createElement("div");
    for (const prop of [
      "boxSizing",
      "fontFamily",
      "fontSize",
      "fontWeight",
      "fontStyle",
      "letterSpacing",
      "lineHeight",
      "paddingTop",
      "paddingRight",
      "paddingBottom",
      "paddingLeft",
      "borderTopWidth",
      "borderRightWidth",
      "borderBottomWidth",
      "borderLeftWidth",
      "textAlign",
      "textTransform",
      "wordBreak",
      "overflowWrap",
    ]) {
      mirror.style[prop] = style[prop];
    }
    mirror.style.position = "fixed";
    mirror.style.top = `${rect.top}px`;
    mirror.style.left = `${rect.left}px`;
    mirror.style.width = `${rect.width}px`;
    mirror.style.height = `${rect.height}px`;
    mirror.style.visibility = "hidden";
    mirror.style.pointerEvents = "none";
    mirror.style.overflow = "hidden";
    mirror.style.whiteSpace = activeElement.tagName === "INPUT" ? "pre" : "pre-wrap";

    mirror.textContent = text;
    document.body.appendChild(mirror);
    mirror.scrollTop = activeElement.scrollTop;
    mirror.scrollLeft = activeElement.scrollLeft;

    const textNode = mirror.firstChild;
    if (textNode) {
      for (const issue of currentIssues.slice(0, 16)) {
        const cStart = utf8ByteToCharIndex(text, issue.start);
        const cEnd = utf8ByteToCharIndex(text, issue.end);
        if (cStart >= cEnd || cEnd > text.length) {
          continue;
        }
        try {
          const range = document.createRange();
          range.setStart(textNode, cStart);
          range.setEnd(textNode, cEnd);
          for (const r of range.getClientRects()) {
            addMark(rect, r, issue);
          }
        } catch (_err) {
          // Ignore transient range bounds mismatch during rapid edits.
        }
      }
    }
    mirror.remove();
  }

  function renderPill() {
    if (isGoogleDocsMode && gdocsAdapter) {
      gdocsAdapter.renderPill();
      return;
    }
    ensureUi();
    if (!activeElement || !activeElement.isConnected || isHostDisabled) {
      hideAllOverlay();
      return;
    }
    const count = currentIssues.length;
    pillEl.classList.toggle("gc-pill-typing", isTyping);
    pillEl.classList.toggle("gc-pill-issues", !isTyping && count > 0);
    pillEl.classList.toggle("gc-pill-busy", !isTyping && isAnalyzing);
    pillEl.innerHTML = "";

    if (isTyping) {
      // Calm, steady indicator while typing: never flash red counts or a busy spinner mid-word.
      const quietDot = document.createElement("span");
      quietDot.className = "gc-typing-dot";
      pillEl.appendChild(quietDot);
      pillEl.title = "GrammarCraft: aguardando pausa na digitação…";
    } else if (isAnalyzing && count === 0) {
      const spin = document.createElement("span");
      spin.className = "gc-spinner";
      pillEl.appendChild(spin);
      pillEl.title = "GrammarCraft: analisando…";
    } else if (count > 0) {
      pillEl.textContent = count > 99 ? "99+" : String(count);
      pillEl.title = `GrammarCraft: ${count} ${count === 1 ? "sugestão" : "sugestões"}`;
    } else {
      pillEl.innerHTML =
        '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8.5L6.5 11.5L12.5 4.5"/></svg>';
      pillEl.title = "GrammarCraft: tudo certo — clique para melhorar frases";
    }
    positionUi();
  }

  function sourceBadgeLabel(source) {
    if (source === "model") {
      return "Modelo INT8";
    }
    if (source === "spelling") {
      return "Ortografia";
    }
    if (source === "rule") {
      return "Gramática";
    }
    return "Revisão";
  }

  function openPopover(list, anchorRect, mode) {
    ensureUi();
    resetRewriteState();
    popoverIssues = list || [];
    popoverAnchorRect = anchorRect || null;
    popoverMode = mode || "pill";
    popoverEl.hidden = false;
    renderPopoverContent();
    positionUi();
    requestAnimationFrame(() => {
      if (popoverEl && !popoverEl.hidden) {
        popoverEl.classList.add("gc-open");
      }
    });
  }

  function renderPopoverContent() {
    if (!popoverEl || popoverEl.hidden) {
      return;
    }
    if (isGoogleDocsMode && gdocsAdapter) {
      gdocsAdapter.renderPopoverContent();
      return;
    }
    popoverEl.innerHTML = "";

    const header = document.createElement("div");
    header.className = "gc-popover-header";

    const brand = document.createElement("div");
    brand.className = "gc-popover-brand";
    const dot = document.createElement("span");
    dot.className = currentIssues.length > 0 ? "gc-dot gc-dot-err" : "gc-dot";
    brand.appendChild(dot);

    const titleSpan = document.createElement("span");
    titleSpan.textContent =
      currentIssues.length > 0
        ? `GrammarCraft · ${currentIssues.length} ${currentIssues.length === 1 ? "sugestão" : "sugestões"}`
        : "GrammarCraft · Tudo certo";
    brand.appendChild(titleSpan);
    header.appendChild(brand);

    const headerActions = document.createElement("div");
    headerActions.className = "gc-header-actions";

    if (currentIssues.length > 1 && popoverMode === "pill") {
      const fixAll = document.createElement("button");
      fixAll.type = "button";
      fixAll.className = "gc-btn-primary";
      fixAll.textContent = "Corrigir tudo";
      fixAll.addEventListener("click", () => {
        if (!activeElement) {
          return;
        }
        applyAllFixesInElement(activeElement, currentIssues);
        closePopover();
        scheduleAnalyze(FOCUS_SETTLE_MS);
      });
      headerActions.appendChild(fixAll);
    }

    const host = window.location.hostname || "";
    if (host) {
      const pauseBtn = document.createElement("button");
      pauseBtn.type = "button";
      pauseBtn.className = "gc-icon-btn";
      pauseBtn.title = `Pausar GrammarCraft em ${host}`;
      pauseBtn.textContent = "Pausar";
      pauseBtn.addEventListener("click", async () => {
        const res = await sendMsg({ type: "toggleHostDisabled", host });
        if (res && res.ok) {
          isHostDisabled = Boolean(res.disabled);
          if (isHostDisabled) {
            currentIssues = [];
            hideAllOverlay();
          }
        }
      });
      headerActions.appendChild(pauseBtn);
    }

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "gc-icon-btn";
    closeBtn.title = "Fechar";
    closeBtn.textContent = "×";
    closeBtn.addEventListener("click", () => closePopover());
    headerActions.appendChild(closeBtn);

    header.appendChild(headerActions);
    popoverEl.appendChild(header);

    const body = document.createElement("div");
    body.className = "gc-popover-body";
    const fieldText = activeElement ? getElementText(activeElement) : "";

    if (!popoverIssues.length) {
      const empty = document.createElement("div");
      empty.className = "gc-empty";
      empty.textContent = "Nenhum erro encontrado neste texto.";
      body.appendChild(empty);
    } else {
      for (const issue of popoverIssues.slice(0, 6)) {
        const card = document.createElement("div");
        card.className = "gc-issue";

        const top = document.createElement("div");
        top.className = "gc-issue-top";

        const srcBadge = document.createElement("span");
        srcBadge.className = "gc-badge-src";
        srcBadge.textContent = sourceBadgeLabel(issue.source);
        top.appendChild(srcBadge);

        const title = document.createElement("span");
        title.className = "gc-issue-title";
        title.textContent = issue.title;
        top.appendChild(title);
        card.appendChild(top);

        if (issue.explanation) {
          const desc = document.createElement("div");
          desc.className = "gc-issue-desc";
          desc.textContent = issue.explanation;
          card.appendChild(desc);
        }

        const actions = document.createElement("div");
        actions.className = "gc-issue-actions";

        if (Array.isArray(issue.replacements) && issue.replacements.length > 0) {
          for (const rep of issue.replacements.slice(0, 2)) {
            const fixBtn = document.createElement("button");
            fixBtn.type = "button";
            fixBtn.className = "gc-btn-primary";
            fixBtn.textContent = rep;
            fixBtn.addEventListener("click", () => {
              if (!activeElement) {
                return;
              }
              replaceSingleIssue(activeElement, issue, rep);
              closePopover();
              scheduleAnalyze(FOCUS_SETTLE_MS);
            });
            actions.appendChild(fixBtn);
          }
        }

        const snippet = getIssueSnippet(fieldText, issue);
        if (isSingleWordSnippet(snippet)) {
          const dictBtn = document.createElement("button");
          dictBtn.type = "button";
          dictBtn.className = "gc-btn-dict";
          dictBtn.textContent = "+ Dicionário";
          dictBtn.title = `Adicionar "${snippet}" ao dicionário pessoal`;
          dictBtn.addEventListener("click", () => {
            addWordToPersonalDictionary(snippet, fieldText);
          });
          actions.appendChild(dictBtn);
        }

        const dismissBtn = document.createElement("button");
        dismissBtn.type = "button";
        dismissBtn.className = "gc-btn-secondary";
        dismissBtn.textContent = "Ignorar";
        dismissBtn.addEventListener("click", () => {
          dismissedKeys.add(`${issue.rule_id}:${issue.start}:${issue.end}`);
          currentIssues = currentIssues.filter(
            (item) =>
              `${item.rule_id}:${item.start}:${item.end}` !==
              `${issue.rule_id}:${issue.start}:${issue.end}`
          );
          closePopover();
          renderUnderlines();
          renderPill();
        });
        actions.appendChild(dismissBtn);

        card.appendChild(actions);
        body.appendChild(card);
      }
    }

    renderRewriteSection(body, (proposal, baseText, baseCharOffset) => {
      if (!activeElement) {
        return;
      }
      const applied = applyRewriteProposalInElement(
        activeElement,
        baseText,
        proposal,
        baseCharOffset
      );
      if (applied) {
        showFloatingToast("Frase melhorada aplicada");
        closePopover();
        scheduleAnalyze(FOCUS_SETTLE_MS);
      } else {
        copyTextToClipboard(proposal.rewritten).then((copied) => {
          showFloatingToast(
            copied
              ? "Frase melhorada copiada — pressione Ctrl+V"
              : "Não foi possível aplicar a reescrita."
          );
        });
      }
    });

    if (fieldText.trim().length >= 2) {
      const footer = document.createElement("div");
      footer.className = "gc-popover-footer";

      const rewriteBtn = document.createElement("button");
      rewriteBtn.type = "button";
      rewriteBtn.className = "gc-btn-rewrite";
      rewriteBtn.disabled = rewriteState.status === "loading";
      rewriteBtn.textContent =
        rewriteState.status === "loading" ? "✨ Melhorando…" : "✨ Melhorar frase";
      rewriteBtn.addEventListener("click", () => {
        if (!activeElement) {
          return;
        }
        const target = extractRewriteTargetFromElement(activeElement);
        requestSentenceRewrite(target.text, target.baseCharOffset);
      });
      footer.appendChild(rewriteBtn);
      body.appendChild(footer);
    }

    popoverEl.appendChild(body);
  }

  function computeSingleParagraphDelta(text) {
    const encoder = new TextEncoder();
    const lines = text.split("\n");
    if (!prevParagraphs || prevParagraphs.length !== lines.length || lines.length <= 1) {
      prevParagraphs = lines;
      return { text, offset: 0, char_offset: 0, isDelta: false };
    }
    let changedIdx = -1;
    for (let i = 0; i < lines.length; i += 1) {
      if (lines[i] !== prevParagraphs[i]) {
        if (changedIdx !== -1) {
          prevParagraphs = lines;
          return { text, offset: 0, char_offset: 0, isDelta: false };
        }
        changedIdx = i;
      }
    }
    prevParagraphs = lines;
    if (changedIdx === -1) {
      return null;
    }
    const prefix = lines.slice(0, changedIdx).join("\n") + (changedIdx > 0 ? "\n" : "");
    return {
      text: lines[changedIdx],
      offset: encoder.encode(prefix).length,
      char_offset: prefix.length,
      isDelta: true,
      lineEndOffset: encoder.encode(prefix + lines[changedIdx]).length,
    };
  }

  function attachObservers(el) {
    detachObservers();
    if (!el) {
      return;
    }
    if (typeof ResizeObserver !== "undefined") {
      resizeObserver = new ResizeObserver(() => scheduleReposition(true));
      resizeObserver.observe(el);
    }
    if (el.isContentEditable && typeof MutationObserver !== "undefined") {
      mutationObserver = new MutationObserver(() => {
        if (el === activeElement) {
          scheduleReposition(false);
        }
      });
      mutationObserver.observe(el, { childList: true, subtree: true, characterData: true });
    }
  }

  function detachObservers() {
    if (resizeObserver) {
      resizeObserver.disconnect();
      resizeObserver = null;
    }
    if (mutationObserver) {
      mutationObserver.disconnect();
      mutationObserver = null;
    }
  }

  function activateElement(el, options = {}) {
    if (!el || el === activeElement) {
      return;
    }
    clearTimeout(debounceTimer);
    debounceTimer = null;
    analysisSeq += 1;
    activeElement = el;
    prevParagraphs = null;
    dismissedKeys.clear();
    currentIssues = [];
    isTyping = Boolean(options.typing);
    isAnalyzing = false;
    lastTextNonEmpty = getElementText(el).trim().length >= 2;
    closePopover();
    attachObservers(el);
    renderUnderlines();
    renderPill();
    if (!options.skipInitialAnalyze && !isTyping && lastTextNonEmpty) {
      scheduleAnalyze(FOCUS_SETTLE_MS);
    }
  }

  function markUserTyping(el, delayMs = IDLE_DEBOUNCE_MS) {
    if (!el) {
      return;
    }
    if (el !== activeElement) {
      activateElement(el, { typing: true, skipInitialAnalyze: true });
    }
    isTyping = true;
    analysisSeq += 1;
    const seq = analysisSeq;
    clearTimeout(debounceTimer);
    debounceTimer = null;
    isAnalyzing = false;

    if (popoverEl && !popoverEl.hidden) {
      closePopover();
    }
    clearUnderlinesWhileTyping();

    const trimmed = getElementText(el).trim();
    lastTextNonEmpty = trimmed.length >= 2;
    if (!lastTextNonEmpty) {
      prevParagraphs = null;
      currentIssues = [];
      isTyping = false;
      renderUnderlines();
      renderPill();
      return;
    }

    renderPill();

    const targetSnapshot = el;
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      if (seq !== analysisSeq || activeElement !== targetSnapshot || !targetSnapshot.isConnected) {
        return;
      }
      isTyping = false;
      runAnalysis(targetSnapshot, seq);
    }, delayMs);
  }

  function scheduleAnalyze(delayMs = IDLE_DEBOUNCE_MS) {
    clearTimeout(debounceTimer);
    debounceTimer = null;
    if (!activeElement || isTyping) {
      return;
    }
    const trimmed = getElementText(activeElement).trim();
    lastTextNonEmpty = trimmed.length >= 2;
    if (!lastTextNonEmpty) {
      prevParagraphs = null;
      currentIssues = [];
      isAnalyzing = false;
      renderUnderlines();
      renderPill();
      return;
    }

    analysisSeq += 1;
    const seq = analysisSeq;
    const targetSnapshot = activeElement;
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      if (
        seq !== analysisSeq ||
        isTyping ||
        !activeElement ||
        activeElement !== targetSnapshot ||
        !activeElement.isConnected
      ) {
        return;
      }
      runAnalysis(targetSnapshot, seq);
    }, delayMs);
  }

  async function runAnalysis(targetSnapshot, seq) {
    if (
      seq !== analysisSeq ||
      isTyping ||
      !activeElement ||
      activeElement !== targetSnapshot ||
      !activeElement.isConnected
    ) {
      isAnalyzing = false;
      return;
    }
    const text = getElementText(activeElement);
    lastTextNonEmpty = text.trim().length >= 2;
    if (!lastTextNonEmpty) {
      prevParagraphs = null;
      currentIssues = [];
      isAnalyzing = false;
      renderUnderlines();
      renderPill();
      return;
    }

    isAnalyzing = true;
    renderPill();

    const delta = computeSingleParagraphDelta(text);
    const payload = delta || { text, offset: 0, char_offset: 0, isDelta: false };
    const report = await sendMsg({
      type: "analyze",
      text: payload.text,
      offset: payload.offset,
      char_offset: payload.char_offset,
      fast_only: true,
      host: window.location.hostname || "",
    });
    // Discard stale in-flight response immediately if user resumed typing or switched fields.
    if (seq !== analysisSeq || isTyping || activeElement !== targetSnapshot) {
      if (seq === analysisSeq) {
        isAnalyzing = false;
      }
      return;
    }
    isAnalyzing = false;
    if (!report || !report.ok || report.disabled) {
      isHostDisabled = Boolean(report && report.disabled);
      currentIssues = [];
      renderUnderlines();
      renderPill();
      return;
    }
    isHostDisabled = false;
    const incoming = filterIssuesAgainstSessionDict(
      (report.issues || []).filter(
        (issue) => !dismissedKeys.has(`${issue.rule_id}:${issue.start}:${issue.end}`)
      ),
      text
    );
    if (payload.isDelta) {
      const kept = currentIssues.filter(
        (item) => item.end <= payload.offset || item.start >= payload.lineEndOffset
      );
      currentIssues = [...kept, ...incoming];
    } else {
      currentIssues = incoming;
    }
    if (currentIssues.length === 0 && popoverMode === "issue") {
      closePopover();
    } else if (popoverEl && !popoverEl.hidden && popoverMode === "pill") {
      popoverIssues = currentIssues;
      renderPopoverContent();
    }
    renderUnderlines();
    renderPill();
  }

  // ---------------------------------------------------------------------------
  // Dedicated Google Docs (docs.google.com/document/*) Canvas Adapter
  // ---------------------------------------------------------------------------

  const GDOCS_CONTAINER_SELECTORS = [
    ".kix-appview-editor",
    ".kix-rotatingtilemanager",
    "#docs-editor",
    "#docs-editor-container",
  ];
  const GDOCS_IFRAME_SELECTOR = "iframe.docs-texteventtarget-iframe";
  const GDOCS_MAX_BUFFER_CHARS = 1800;
  const GDOCS_MAX_BUFFER_PARAGRAPHS = 6;
  const GDOCS_MAX_DOM_CHARS = 4000;
  const GDOCS_CHROME_LABEL_RE =
    /^(document content|conte[úu]do do documento|page\s*\d+|p[áa]gina\s*\d+|header|footer|cabe[çc]alho|rodap[ée]|canvas|tela)$/i;

  function isGoogleDocsLocation(loc, isTopFrame = true) {
    if (!isTopFrame || !loc) {
      return false;
    }
    const hostname = String(loc.hostname || "").toLowerCase();
    const pathname = String(loc.pathname || "");
    return hostname === "docs.google.com" && pathname.startsWith("/document/");
  }

  function cleanGoogleDocsText(raw) {
    return String(raw || "")
      .replace(/[\u200b\u200c\u200d\ufeff\u2060]/g, "")
      .replace(/\u00a0/g, " ")
      .replace(/\r\n?/g, "\n");
  }

  function isGoogleDocsChromeLabel(text) {
    const trimmed = cleanGoogleDocsText(text).trim();
    if (!trimmed) {
      return true;
    }
    return GDOCS_CHROME_LABEL_RE.test(trimmed);
  }

  function createRollingParagraphBuffer(
    maxChars = GDOCS_MAX_BUFFER_CHARS,
    maxParagraphs = GDOCS_MAX_BUFFER_PARAGRAPHS
  ) {
    let text = "";
    let cursor = 0;
    let boundaryPending = false;
    let selectAllPending = false;

    function trimToBounds() {
      if (maxParagraphs > 0) {
        const parts = text.split("\n");
        if (parts.length > maxParagraphs) {
          const dropCount = parts.length - maxParagraphs;
          const dropped = parts.slice(0, dropCount).join("\n").length + 1;
          text = parts.slice(dropCount).join("\n");
          cursor = Math.max(0, cursor - dropped);
        }
      }
      if (text.length > maxChars) {
        let cut = text.length - maxChars;
        const nl = text.indexOf("\n", cut);
        if (nl !== -1 && nl < text.length - 40) {
          cut = nl + 1;
        } else {
          const sp = text.indexOf(" ", cut);
          if (sp !== -1 && sp < cut + 40) {
            cut = sp + 1;
          }
        }
        text = text.slice(cut);
        cursor = Math.max(0, Math.min(text.length, cursor - cut));
      }
    }

    function insert(raw) {
      const str = cleanGoogleDocsText(raw);
      if (!str) {
        return false;
      }
      if (selectAllPending) {
        text = "";
        cursor = 0;
        selectAllPending = false;
        boundaryPending = false;
      } else if (boundaryPending) {
        if (text.length > 0 && !text.endsWith("\n")) {
          text += "\n";
        }
        cursor = text.length;
        boundaryPending = false;
      }
      text = text.slice(0, cursor) + str + text.slice(cursor);
      cursor += str.length;
      trimToBounds();
      return true;
    }

    function newline() {
      if (selectAllPending) {
        text = "";
        cursor = 0;
        selectAllPending = false;
        boundaryPending = false;
        return true;
      }
      if (boundaryPending) {
        cursor = text.length;
        boundaryPending = false;
      }
      text = text.slice(0, cursor) + "\n" + text.slice(cursor);
      cursor += 1;
      trimToBounds();
      return true;
    }

    function backspace(byWord = false) {
      if (selectAllPending) {
        text = "";
        cursor = 0;
        selectAllPending = false;
        boundaryPending = false;
        return true;
      }
      if (boundaryPending) {
        cursor = text.length;
        boundaryPending = false;
      }
      if (cursor <= 0) {
        return false;
      }
      let nextCursor = cursor - 1;
      if (byWord) {
        let idx = cursor;
        while (idx > 0 && text[idx - 1] === " ") {
          idx -= 1;
        }
        if (idx > 0 && text[idx - 1] === "\n") {
          idx -= 1;
        } else {
          while (idx > 0 && text[idx - 1] !== " " && text[idx - 1] !== "\n") {
            idx -= 1;
          }
        }
        nextCursor = idx;
      } else if (cursor >= 2) {
        const low = text.charCodeAt(cursor - 1);
        const high = text.charCodeAt(cursor - 2);
        if (low >= 0xdc00 && low <= 0xdfff && high >= 0xd800 && high <= 0xdbff) {
          nextCursor = cursor - 2;
        }
      }
      text = text.slice(0, nextCursor) + text.slice(cursor);
      cursor = nextCursor;
      return true;
    }

    function deleteForward(byWord = false) {
      if (selectAllPending) {
        text = "";
        cursor = 0;
        selectAllPending = false;
        boundaryPending = false;
        return true;
      }
      if (boundaryPending) {
        cursor = text.length;
        boundaryPending = false;
      }
      if (cursor >= text.length) {
        return false;
      }
      let delEnd = cursor + 1;
      if (byWord) {
        let idx = cursor;
        while (idx < text.length && text[idx] === " ") {
          idx += 1;
        }
        if (idx < text.length && text[idx] === "\n") {
          idx += 1;
        } else {
          while (idx < text.length && text[idx] !== " " && text[idx] !== "\n") {
            idx += 1;
          }
        }
        delEnd = idx;
      } else if (cursor + 1 < text.length) {
        const high = text.charCodeAt(cursor);
        const low = text.charCodeAt(cursor + 1);
        if (high >= 0xd800 && high <= 0xdbff && low >= 0xdc00 && low <= 0xdfff) {
          delEnd = cursor + 2;
        }
      }
      text = text.slice(0, cursor) + text.slice(delEnd);
      return true;
    }

    function moveCursor(delta) {
      selectAllPending = false;
      if (boundaryPending) {
        return;
      }
      cursor = Math.max(0, Math.min(text.length, cursor + delta));
    }

    function markBoundary() {
      selectAllPending = false;
      boundaryPending = true;
    }

    function markSelectAll() {
      selectAllPending = true;
    }

    function setText(raw) {
      text = cleanGoogleDocsText(raw);
      cursor = text.length;
      boundaryPending = false;
      selectAllPending = false;
      trimToBounds();
    }

    function clear() {
      text = "";
      cursor = 0;
      boundaryPending = false;
      selectAllPending = false;
    }

    function getText() {
      return text;
    }

    function getCurrentParagraph() {
      if (!text) {
        return "";
      }
      const before = text.lastIndexOf("\n", Math.max(0, cursor - 1));
      const start = before === -1 ? 0 : before + 1;
      const after = text.indexOf("\n", cursor);
      const end = after === -1 ? text.length : after;
      const slice = text.slice(start, end);
      if (slice.trim().length > 0) {
        return slice;
      }
      const nonEmpty = text
        .split("\n")
        .map((p) => p.trim())
        .filter(Boolean);
      return nonEmpty.length ? nonEmpty[nonEmpty.length - 1] : "";
    }

    return {
      insert,
      newline,
      backspace,
      deleteForward,
      moveCursor,
      markBoundary,
      markSelectAll,
      setText,
      clear,
      getText,
      getCurrentParagraph,
      getCursor: () => cursor,
    };
  }

  function computeGoogleDocsPillCoords(containerRect, pillW, pillH, viewportW, viewportH) {
    const RIGHT_CLEARANCE = 28;
    const BOTTOM_CLEARANCE = 24;
    const MARGIN = 16;

    let rightEdge = viewportW - RIGHT_CLEARANCE;
    let bottomEdge = viewportH - BOTTOM_CLEARANCE;

    if (
      containerRect &&
      containerRect.width >= MIN_FIELD_WIDTH &&
      containerRect.height >= 120
    ) {
      rightEdge = Math.min(viewportW - MARGIN, containerRect.right - RIGHT_CLEARANCE);
      bottomEdge = Math.min(viewportH - MARGIN, containerRect.bottom - BOTTOM_CLEARANCE);
    }

    const left = Math.round(
      Math.max(MARGIN, Math.min(viewportW - pillW - MARGIN, rightEdge - pillW))
    );
    const top = Math.round(
      Math.max(MARGIN, Math.min(viewportH - pillH - MARGIN, bottomEdge - pillH))
    );
    return { top, left };
  }

  function extractGoogleDocsDomText(rootDoc, container) {
    const scope = container || rootDoc;
    if (!scope || typeof scope.querySelectorAll !== "function") {
      return "";
    }

    function finalizeText(chunks) {
      const joined = cleanGoogleDocsText(chunks.join("\n"))
        .replace(/[ \t]+\n/g, "\n")
        .replace(/\n{3,}/g, "\n\n")
        .trim();
      if (!joined || isGoogleDocsChromeLabel(joined)) {
        return "";
      }
      if (joined.length > GDOCS_MAX_DOM_CHARS) {
        const tail = joined.slice(joined.length - GDOCS_MAX_DOM_CHARS);
        const nl = tail.indexOf("\n");
        return nl !== -1 && nl < 200 ? tail.slice(nl + 1).trim() : tail.trim();
      }
      return joined;
    }

    // 1a. Legacy / accessibility paragraph or line nodes.
    const paragraphs = scope.querySelectorAll(".kix-paragraphrenderer");
    if (paragraphs && paragraphs.length > 0) {
      const lines = [];
      for (const p of paragraphs) {
        const t = cleanGoogleDocsText(p.textContent || "").trim();
        if (t && !isGoogleDocsChromeLabel(t)) {
          lines.push(t);
        }
      }
      const res = finalizeText(lines);
      if (res.length >= 2) {
        return res;
      }
    }

    const lineBlocks = scope.querySelectorAll(".kix-lineview-text-block");
    if (lineBlocks && lineBlocks.length > 0) {
      const lines = [];
      for (const lb of lineBlocks) {
        const t = cleanGoogleDocsText(lb.textContent || "").trim();
        if (t && !isGoogleDocsChromeLabel(t)) {
          lines.push(t);
        }
      }
      const res = finalizeText(lines);
      if (res.length >= 2) {
        return res;
      }
    }

    const wordNodes = scope.querySelectorAll(".kix-wordhtmlgenerator-word-node");
    if (wordNodes && wordNodes.length > 0) {
      const words = [];
      for (const wn of wordNodes) {
        const t = cleanGoogleDocsText(wn.textContent || "");
        if (t) {
          words.push(t);
        }
      }
      const res = finalizeText([words.join("")]);
      if (res.length >= 2) {
        return res;
      }
    }

    // 1b. Modern canvas accessibility SVG layer (rect[aria-label] inside paragraph groups).
    const svgLabels = scope.querySelectorAll(
      'svg [role="paragraph"] [aria-label], svg rect[aria-label]'
    );
    if (svgLabels && svgLabels.length > 0) {
      const lines = [];
      for (const el of svgLabels) {
        const label = cleanGoogleDocsText(el.getAttribute && el.getAttribute("aria-label") || "").trim();
        if (label && !isGoogleDocsChromeLabel(label)) {
          lines.push(label);
        }
      }
      const res = finalizeText(lines);
      if (res.length >= 2) {
        return res;
      }
    }

    // 1c. Accessibility textbox region inside the editor container (excluding hidden 1x1 iframe).
    const textboxes = scope.querySelectorAll('[role="textbox"]');
    if (textboxes && textboxes.length > 0) {
      const chunks = [];
      for (const tb of textboxes) {
        if (tb.tagName === "IFRAME") {
          continue;
        }
        const rect = typeof tb.getBoundingClientRect === "function" ? tb.getBoundingClientRect() : null;
        if (rect && rect.width <= 2 && rect.height <= 2) {
          continue;
        }
        const t = cleanGoogleDocsText(tb.innerText || tb.textContent || "").trim();
        if (t && !isGoogleDocsChromeLabel(t)) {
          chunks.push(t);
        }
      }
      const res = finalizeText(chunks);
      if (res.length >= 2) {
        return res;
      }
    }

    return "";
  }

  async function copyTextToClipboard(text) {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      try {
        await navigator.clipboard.writeText(text);
        return true;
      } catch (_err) {
        // Fall through to execCommand fallback.
      }
    }
    try {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.setAttribute("readonly", "");
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      ta.style.pointerEvents = "none";
      ta.style.left = "-9999px";
      (document.body || document.documentElement).appendChild(ta);
      ta.select();
      const ok = Boolean(document.execCommand && document.execCommand("copy"));
      ta.remove();
      return ok;
    } catch (_err) {
      return false;
    }
  }

  async function readClipboardTextSafe() {
    if (navigator.clipboard && typeof navigator.clipboard.readText === "function") {
      try {
        return cleanGoogleDocsText(await navigator.clipboard.readText());
      } catch (_err) {
        return "";
      }
    }
    return "";
  }

  function showFloatingToast(message, durationMs = 2800) {
    ensureUi();
    if (!toastEl || !pillEl) {
      return;
    }
    clearTimeout(toastTimer);
    toastEl.textContent = message;
    toastEl.hidden = false;

    const anchor = pillEl.getBoundingClientRect();
    const toastW = toastEl.offsetWidth || 260;
    const toastH = toastEl.offsetHeight || 32;
    const top = Math.max(
      VIEWPORT_MARGIN,
      Math.min(window.innerHeight - toastH - VIEWPORT_MARGIN, anchor.top - toastH - 10)
    );
    const left = Math.max(
      VIEWPORT_MARGIN,
      Math.min(window.innerWidth - toastW - VIEWPORT_MARGIN, anchor.right - toastW)
    );
    toastEl.style.top = `${Math.round(top)}px`;
    toastEl.style.left = `${Math.round(left)}px`;

    requestAnimationFrame(() => {
      if (toastEl && !toastEl.hidden) {
        toastEl.classList.add("gc-open");
      }
    });

    toastTimer = setTimeout(() => {
      if (toastEl) {
        toastEl.classList.remove("gc-open");
        setTimeout(() => {
          if (toastEl && !toastEl.classList.contains("gc-open")) {
            toastEl.hidden = true;
          }
        }, 160);
      }
    }, durationMs);
  }

  function initGoogleDocsAdapter() {
    const buffer = createRollingParagraphBuffer();
    let containerEl = null;
    let boundIframe = null;
    let boundIframeDoc = null;
    let boundIframeEditable = null;
    let containerResizeObserver = null;
    let domWatchObserver = null;
    let domWatchDebounce = null;
    let selectionTimer = null;
    let gdocsIdlePollTimer = null;
    let lastGdocsKeystrokeAt = 0;
    let lastGdocsTextChangeAt = 0;
    let lastObservedDomText = "";

    let isComposing = false;
    let lastInserted = { text: "", ts: 0, via: "" };
    let lastControl = { key: "", ts: 0 };
    let pendingKeyTimer = null;
    let pendingKeyChar = null;

    let analyzedText = "";
    let sourceMode = "idle"; // "idle" | "buffer" | "selection" | "dom" | "clipboard"
    let inlineNotice = "";
    let inlineNoticeTimer = null;

    function extractGoogleDocsText() {
      return extractGoogleDocsDomText(document, containerEl);
    }

    function markGdocsTypingActivity(isPaste = false) {
      lastGdocsKeystrokeAt = Date.now();
      isTyping = true;
      analysisSeq += 1;
      isAnalyzing = false;
      clearTimeout(debounceTimer);
      debounceTimer = null;
      if (popoverEl && !popoverEl.hidden) {
        closePopover();
      }
      if (!isPaste) {
        renderGoogleDocsPill();
      }
    }

    function setInlineNotice(msg, durationMs = 3000) {
      clearTimeout(inlineNoticeTimer);
      inlineNotice = msg;
      if (popoverEl && !popoverEl.hidden) {
        renderPopoverContent();
        positionUi();
      }
      if (msg) {
        inlineNoticeTimer = setTimeout(() => {
          inlineNotice = "";
          if (popoverEl && !popoverEl.hidden) {
            renderPopoverContent();
          }
        }, durationMs);
      }
    }

    function findContainer() {
      for (const sel of GDOCS_CONTAINER_SELECTORS) {
        const el = document.querySelector(sel);
        if (el && el.isConnected) {
          const rect = el.getBoundingClientRect();
          if (rect.width >= MIN_FIELD_WIDTH && rect.height >= 120) {
            return el;
          }
        }
      }
      return null;
    }

    function refreshContainerBinding() {
      const next = findContainer();
      if (next === containerEl) {
        return;
      }
      if (containerResizeObserver) {
        containerResizeObserver.disconnect();
        containerResizeObserver = null;
      }
      containerEl = next;
      if (containerEl && typeof ResizeObserver !== "undefined") {
        containerResizeObserver = new ResizeObserver(() => scheduleReposition(false));
        containerResizeObserver.observe(containerEl);
      }
      positionGoogleDocsUi();
    }

    function readIframeSelectionText() {
      try {
        if (!boundIframeDoc) {
          return "";
        }
        const sel = boundIframeDoc.getSelection && boundIframeDoc.getSelection();
        const selText = sel ? cleanGoogleDocsText(sel.toString()).trim() : "";
        if (selText.length >= 1) {
          return selText;
        }
        if (boundIframeEditable) {
          const inner = cleanGoogleDocsText(
            boundIframeEditable.innerText || boundIframeEditable.textContent || ""
          ).trim();
          if (inner.length >= 2 && !isGoogleDocsChromeLabel(inner)) {
            return inner;
          }
        }
      } catch (_err) {
        // Ignore transient detached iframe errors.
      }
      return "";
    }

    function readAnySelectionText() {
      const iframeSel = readIframeSelectionText();
      if (iframeSel.length >= 2) {
        return iframeSel;
      }
      try {
        const topSel = window.getSelection && window.getSelection();
        const topText = topSel ? cleanGoogleDocsText(topSel.toString()).trim() : "";
        if (topText.length >= 2 && !isGoogleDocsChromeLabel(topText)) {
          return topText;
        }
      } catch (_err) {
        // Ignore selection read errors.
      }
      return "";
    }

    function flushPendingKey() {
      if (pendingKeyTimer) {
        clearTimeout(pendingKeyTimer);
        pendingKeyTimer = null;
      }
      if (pendingKeyChar !== null) {
        const ch = pendingKeyChar;
        pendingKeyChar = null;
        if (buffer.insert(ch)) {
          lastInserted = { text: ch, ts: Date.now(), via: "keydown" };
          onBufferMutated();
        }
      }
    }

    function onBufferMutated(isPaste = false) {
      const text = buffer.getText();
      lastGdocsTextChangeAt = Date.now();
      analysisSeq += 1;
      sourceMode = text.trim().length >= 2 ? "buffer" : "idle";
      scheduleGoogleDocsAnalyze(
        text,
        sourceMode,
        false,
        isPaste ? PASTE_SETTLE_MS : IDLE_DEBOUNCE_MS
      );
    }

    function bindEventIframe() {
      const iframe = document.querySelector(GDOCS_IFRAME_SELECTOR);
      if (!iframe || !iframe.isConnected) {
        return false;
      }
      let iframeDoc = null;
      try {
        iframeDoc = iframe.contentDocument || (iframe.contentWindow && iframe.contentWindow.document);
      } catch (_err) {
        return false;
      }
      if (!iframeDoc) {
        return false;
      }
      if (iframe === boundIframe && iframeDoc === boundIframeDoc) {
        if (!boundIframeEditable || !boundIframeEditable.isConnected) {
          boundIframeEditable =
            iframeDoc.querySelector('[contenteditable="true"], [contenteditable=""], [role="textbox"]') ||
            iframeDoc.body;
        }
        return true;
      }

      if (iframe !== boundIframe) {
        iframe.addEventListener("load", () => bindEventIframe(), { once: true });
      }
      boundIframe = iframe;
      boundIframeDoc = iframeDoc;
      boundIframeEditable =
        iframeDoc.querySelector('[contenteditable="true"], [contenteditable=""], [role="textbox"]') ||
        iframeDoc.body;

      iframeDoc.addEventListener(
        "compositionstart",
        () => {
          isComposing = true;
          clearTimeout(pendingKeyTimer);
          pendingKeyTimer = null;
          pendingKeyChar = null;
          markGdocsTypingActivity(false);
        },
        true
      );

      iframeDoc.addEventListener(
        "compositionupdate",
        () => {
          markGdocsTypingActivity(false);
        },
        true
      );

      iframeDoc.addEventListener(
        "beforeinput",
        (ev) => {
          const inputType = (ev && ev.inputType) || "";
          markGdocsTypingActivity(inputType === "insertFromPaste");
        },
        true
      );

      iframeDoc.addEventListener(
        "compositionend",
        (ev) => {
          isComposing = false;
          clearTimeout(pendingKeyTimer);
          pendingKeyTimer = null;
          pendingKeyChar = null;
          const data = cleanGoogleDocsText(ev && ev.data);
          if (data && buffer.insert(data)) {
            lastInserted = { text: data, ts: Date.now(), via: "compositionend" };
            onBufferMutated(false);
          }
        },
        true
      );

      iframeDoc.addEventListener(
        "paste",
        (ev) => {
          clearTimeout(pendingKeyTimer);
          pendingKeyTimer = null;
          pendingKeyChar = null;
          markGdocsTypingActivity(true);
          const pasted = cleanGoogleDocsText(
            ev && ev.clipboardData && ev.clipboardData.getData("text/plain")
          );
          if (pasted && buffer.insert(pasted)) {
            lastInserted = { text: pasted, ts: Date.now(), via: "paste" };
            onBufferMutated(true);
          }
        },
        true
      );

      iframeDoc.addEventListener(
        "copy",
        (ev) => {
          const copied = cleanGoogleDocsText(
            (ev && ev.clipboardData && ev.clipboardData.getData("text/plain")) ||
              readAnySelectionText()
          ).trim();
          if (copied.length >= 2) {
            sourceMode = "selection";
            scheduleGoogleDocsAnalyze(copied, "selection", true);
          }
        },
        false
      );

      iframeDoc.addEventListener(
        "input",
        (ev) => {
          clearTimeout(pendingKeyTimer);
          pendingKeyTimer = null;
          pendingKeyChar = null;

          const inputType = (ev && ev.inputType) || "";
          const now = Date.now();
          if (isComposing || inputType === "insertCompositionText") {
            return;
          }
          if (inputType === "insertFromPaste" && lastInserted.via === "paste" && now - lastInserted.ts < 80) {
            return;
          }
          if (inputType === "deleteContentBackward" || inputType === "deleteWordBackward") {
            if (lastControl.key === "Backspace" && now - lastControl.ts < 60) {
              return;
            }
            if (buffer.backspace(inputType === "deleteWordBackward")) {
              onBufferMutated();
            }
            return;
          }
          if (inputType === "deleteContentForward" || inputType === "deleteWordForward") {
            if (lastControl.key === "Delete" && now - lastControl.ts < 60) {
              return;
            }
            if (buffer.deleteForward(inputType === "deleteWordForward")) {
              onBufferMutated();
            }
            return;
          }
          if (inputType === "insertParagraph" || inputType === "insertLineBreak") {
            if (lastControl.key === "Enter" && now - lastControl.ts < 60) {
              return;
            }
            if (buffer.newline()) {
              onBufferMutated();
            }
            return;
          }
          const data = cleanGoogleDocsText(ev && ev.data);
          if (data) {
            if (
              lastInserted.via === "compositionend" &&
              lastInserted.text === data &&
              now - lastInserted.ts < 80
            ) {
              return;
            }
            if (buffer.insert(data)) {
              lastInserted = { text: data, ts: now, via: "input" };
              onBufferMutated();
            }
          }
        },
        true
      );

      iframeDoc.addEventListener(
        "keydown",
        (ev) => {
          if (!ev) {
            return;
          }
          if (ev.key === "Escape") {
            closePopover();
            return;
          }
          if (!isNonTypingKeyEvent(ev)) {
            markGdocsTypingActivity(false);
          }
          if (ev.isComposing || ev.key === "Dead" || ev.key === "Process" || isComposing) {
            return;
          }
          const now = Date.now();
          const hasMod = Boolean(ev.ctrlKey || ev.metaKey);

          if (hasMod && !ev.altKey) {
            const lower = String(ev.key || "").toLowerCase();
            if (lower === "a") {
              buffer.markSelectAll();
              return;
            }
            if (lower === "z" || lower === "y") {
              buffer.markBoundary();
              return;
            }
            if (lower === "x") {
              buffer.markBoundary();
              return;
            }
            if (ev.key === "Backspace") {
              flushPendingKey();
              lastControl = { key: "Backspace", ts: now };
              if (buffer.backspace(true)) {
                onBufferMutated();
              }
              return;
            }
            if (ev.key === "Delete") {
              flushPendingKey();
              lastControl = { key: "Delete", ts: now };
              if (buffer.deleteForward(true)) {
                onBufferMutated();
              }
              return;
            }
            return;
          }

          if (ev.key === "Backspace") {
            flushPendingKey();
            lastControl = { key: "Backspace", ts: now };
            if (buffer.backspace(Boolean(ev.altKey))) {
              onBufferMutated();
            }
            return;
          }
          if (ev.key === "Delete") {
            flushPendingKey();
            lastControl = { key: "Delete", ts: now };
            if (buffer.deleteForward(Boolean(ev.altKey))) {
              onBufferMutated();
            }
            return;
          }
          if (ev.key === "Enter") {
            flushPendingKey();
            lastControl = { key: "Enter", ts: now };
            if (buffer.newline()) {
              onBufferMutated();
            }
            return;
          }
          if (ev.key === "ArrowLeft") {
            flushPendingKey();
            buffer.moveCursor(-1);
            return;
          }
          if (ev.key === "ArrowRight") {
            flushPendingKey();
            buffer.moveCursor(1);
            return;
          }
          if (
            ev.key === "ArrowUp" ||
            ev.key === "ArrowDown" ||
            ev.key === "Home" ||
            ev.key === "End" ||
            ev.key === "PageUp" ||
            ev.key === "PageDown"
          ) {
            flushPendingKey();
            buffer.markBoundary();
            return;
          }
          if (ev.key === "Tab") {
            flushPendingKey();
            if (buffer.insert(" ")) {
              onBufferMutated();
            }
            return;
          }
          if (typeof ev.key === "string" && ev.key.length === 1 && !ev.altKey && !hasMod) {
            flushPendingKey();
            pendingKeyChar = ev.key;
            pendingKeyTimer = setTimeout(() => {
              flushPendingKey();
            }, 20);
          }
        },
        true
      );

      iframeDoc.addEventListener("selectionchange", () => {
        scheduleSelectionSync(false);
      });

      return true;
    }

    function scheduleSelectionSync(fromMouseUp) {
      clearTimeout(selectionTimer);
      selectionTimer = setTimeout(() => {
        const sel = readAnySelectionText();
        if (sel.length >= 2) {
          sourceMode = "selection";
          scheduleGoogleDocsAnalyze(sel, "selection", false);
          return;
        }
        if (fromMouseUp) {
          // Clicking onto a new spot on the canvas without selection starts a clean boundary.
          buffer.markBoundary();
          const domText = extractGoogleDocsDomText(document, containerEl);
          if (domText.length >= 2 && domText !== analyzedText && buffer.getText().trim().length < 2) {
            sourceMode = "dom";
            scheduleGoogleDocsAnalyze(domText, "dom", false);
          }
        }
      }, 45);
    }

    function scheduleGoogleDocsAnalyze(
      textOverride = null,
      modeOverride = null,
      immediate = false,
      delayOverride = null
    ) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
      if (isHostDisabled) {
        return;
      }

      let candidate = textOverride !== null ? cleanGoogleDocsText(textOverride) : "";
      let mode = modeOverride || sourceMode;

      if (candidate.trim().length < 2) {
        const domText = extractGoogleDocsText();
        if (domText.length >= 2) {
          candidate = domText;
          mode = "dom";
        } else {
          const bufText = buffer.getText();
          if (bufText.trim().length >= 2) {
            candidate = bufText;
            mode = "buffer";
          }
        }
      }

      const trimmed = candidate.trim();
      lastTextNonEmpty = trimmed.length >= 2;
      if (!lastTextNonEmpty) {
        analyzedText = "";
        sourceMode = "idle";
        currentIssues = [];
        isTyping = false;
        isAnalyzing = false;
        renderGoogleDocsPill();
        if (popoverEl && !popoverEl.hidden) {
          popoverIssues = [];
          renderPopoverContent();
        }
        return;
      }

      sourceMode = mode;

      const run = async () => {
        const reqSeq = ++analysisSeq;
        isTyping = false;
        isAnalyzing = true;
        renderGoogleDocsPill();

        const report = await sendMsg({
          type: "analyze",
          text: candidate,
          offset: 0,
          char_offset: 0,
          fast_only: true,
          host: window.location.hostname || "docs.google.com",
        });
        if (reqSeq !== analysisSeq || isTyping) {
          if (reqSeq === analysisSeq) {
            isAnalyzing = false;
          }
          return;
        }
        isAnalyzing = false;
        if (!report || !report.ok || report.disabled) {
          isHostDisabled = Boolean(report && report.disabled);
          currentIssues = [];
          renderGoogleDocsPill();
          return;
        }
        isHostDisabled = false;
        analyzedText = candidate;
        currentIssues = filterIssuesAgainstSessionDict(
          (report.issues || []).filter(
            (issue) => !dismissedKeys.has(`${issue.rule_id}:${issue.start}:${issue.end}`)
          ),
          candidate
        );
        if (popoverEl && !popoverEl.hidden && popoverMode === "pill") {
          popoverIssues = currentIssues;
          renderPopoverContent();
        }
        renderGoogleDocsPill();
      };

      if (immediate) {
        isTyping = false;
        run();
        return;
      }

      const minDelay =
        typeof delayOverride === "number" ? delayOverride : IDLE_DEBOUNCE_MS;
      const scheduledSeq = analysisSeq;

      const scheduleWhenIdle = () => {
        clearTimeout(debounceTimer);
        debounceTimer = null;
        if (scheduledSeq !== analysisSeq) {
          return;
        }
        const now = Date.now();
        const sinceKeystroke = lastGdocsKeystrokeAt ? now - lastGdocsKeystrokeAt : Infinity;
        const sinceTextChange = lastGdocsTextChangeAt ? now - lastGdocsTextChangeAt : Infinity;
        const remaining = Math.max(
          minDelay - sinceKeystroke,
          minDelay - sinceTextChange,
          0
        );
        if (remaining > 0) {
          isTyping = true;
          renderGoogleDocsPill();
          debounceTimer = setTimeout(scheduleWhenIdle, remaining + 15);
          return;
        }
        isTyping = false;
        run();
      };

      if (isTyping) {
        renderGoogleDocsPill();
      }
      debounceTimer = setTimeout(scheduleWhenIdle, minDelay);
    }

    function positionGoogleDocsUi() {
      if (!pillEl || isHostDisabled) {
        hideAllOverlay();
        return;
      }
      if (!containerEl || !containerEl.isConnected) {
        containerEl = findContainer();
      }
      const containerRect = containerEl ? containerEl.getBoundingClientRect() : null;

      if (rootWrapEl) {
        rootWrapEl.classList.toggle("gc-dark", detectDarkTheme(containerEl || document.body));
      }

      if (underlineLayerEl) {
        underlineLayerEl.hidden = true;
      }

      pillEl.hidden = false;
      const pillW = pillEl.offsetWidth || 26;
      const pillH = pillEl.offsetHeight || 24;
      const pillPos = computeGoogleDocsPillCoords(
        containerRect,
        pillW,
        pillH,
        window.innerWidth,
        window.innerHeight
      );
      pillEl.style.top = `${pillPos.top}px`;
      pillEl.style.left = `${pillPos.left}px`;
      requestAnimationFrame(() => {
        if (pillEl && !pillEl.hidden) {
          pillEl.classList.add("gc-visible");
        }
      });

      if (popoverEl && !popoverEl.hidden) {
        const anchor = pillEl.getBoundingClientRect();
        const popW = popoverEl.offsetWidth || 304;
        const popH = popoverEl.offsetHeight || 180;
        const pos = computePopoverCoords(anchor, popW, popH, true);
        popoverEl.style.top = `${pos.top}px`;
        popoverEl.style.left = `${pos.left}px`;
      }
    }

    function renderGoogleDocsPill() {
      ensureUi();
      if (isHostDisabled) {
        hideAllOverlay();
        return;
      }
      const count = currentIssues.length;
      pillEl.classList.toggle("gc-pill-typing", isTyping);
      pillEl.classList.toggle("gc-pill-issues", !isTyping && count > 0);
      pillEl.classList.toggle("gc-pill-busy", !isTyping && isAnalyzing);
      pillEl.innerHTML = "";

      if (isTyping) {
        const quietDot = document.createElement("span");
        quietDot.className = "gc-typing-dot";
        pillEl.appendChild(quietDot);
        pillEl.title = "GrammarCraft (Google Docs): aguardando pausa na digitação…";
      } else if (isAnalyzing && count === 0) {
        const spin = document.createElement("span");
        spin.className = "gc-spinner";
        pillEl.appendChild(spin);
        pillEl.title = "GrammarCraft (Google Docs): analisando…";
      } else if (count > 0) {
        pillEl.textContent = count > 99 ? "99+" : String(count);
        pillEl.title = `GrammarCraft (Google Docs): ${count} ${count === 1 ? "sugestão" : "sugestões"}`;
      } else {
        pillEl.innerHTML =
          '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8.5L6.5 11.5L12.5 4.5"/></svg>';
        pillEl.title =
          sourceMode === "idle"
            ? "GrammarCraft (Google Docs): pronto — clique para revisar"
            : "GrammarCraft (Google Docs): tudo certo — clique para melhorar frases";
      }
      positionGoogleDocsUi();
    }

    function tryDirectIframeApply(originalSlice, replacement) {
      if (!originalSlice || !boundIframeDoc || !boundIframeEditable) {
        return false;
      }
      try {
        const iframeSel = boundIframeDoc.getSelection && boundIframeDoc.getSelection();
        const selText = iframeSel ? cleanGoogleDocsText(iframeSel.toString()).trim() : "";
        if (!selText || selText !== originalSlice.trim()) {
          return false;
        }
        boundIframeEditable.focus();
        if (boundIframeDoc.execCommand && boundIframeDoc.execCommand("insertText", false, replacement)) {
          return true;
        }
      } catch (_err) {
        // Never risk mutating Google Docs on unexpected selection state.
      }
      return false;
    }

    async function applyGoogleDocsReplacement(issue, replacement) {
      let originalSlice = "";
      if (analyzedText && typeof issue.start === "number" && typeof issue.end === "number") {
        const cStart = utf8ByteToCharIndex(analyzedText, issue.start);
        const cEnd = utf8ByteToCharIndex(analyzedText, issue.end);
        originalSlice = analyzedText.slice(cStart, cEnd);
      }

      if (tryDirectIframeApply(originalSlice, replacement)) {
        const key = `${issue.rule_id}:${issue.start}:${issue.end}`;
        currentIssues = currentIssues.filter(
          (item) => `${item.rule_id}:${item.start}:${item.end}` !== key
        );
        popoverIssues = currentIssues;
        const msg = "Correção aplicada no Google Docs";
        setInlineNotice(msg);
        showFloatingToast(msg);
        renderGoogleDocsPill();
        return;
      }

      const copied = await copyTextToClipboard(replacement);
      const msg = copied
        ? "Sugestão copiada — pressione Ctrl+V"
        : `Copie manualmente: ${replacement}`;
      setInlineNotice(msg);
      showFloatingToast(msg);
    }

    async function copyAllCorrectedText() {
      if (!analyzedText || !currentIssues.length) {
        return;
      }
      const sorted = [...currentIssues]
        .filter((i) => Array.isArray(i.replacements) && i.replacements.length > 0)
        .sort((a, b) => b.start - a.start);
      let lastStart = Infinity;
      let updated = analyzedText;
      for (const issue of sorted) {
        if (issue.end > lastStart) {
          continue;
        }
        updated = applyUtf8ByteReplacement(updated, issue.start, issue.end, issue.replacements[0]);
        lastStart = issue.start;
      }
      const copied = await copyTextToClipboard(updated);
      const msg = copied
        ? "Texto corrigido copiado — pressione Ctrl+V"
        : "Não foi possível copiar o texto corrigido.";
      setInlineNotice(msg);
      showFloatingToast(msg);
    }

    async function reviewSelectionOrClipboard() {
      const selected = readAnySelectionText();
      if (selected.length >= 2) {
        dismissedKeys.clear();
        setInlineNotice("");
        scheduleGoogleDocsAnalyze(selected, "selection", true);
        return;
      }
      const domText = extractGoogleDocsDomText(document, containerEl);
      if (domText.length >= 2) {
        dismissedKeys.clear();
        setInlineNotice("");
        scheduleGoogleDocsAnalyze(domText, "dom", true);
        return;
      }
      const clip = (await readClipboardTextSafe()).trim();
      if (clip.length >= 2) {
        dismissedKeys.clear();
        setInlineNotice("Texto da área de transferência analisado.");
        scheduleGoogleDocsAnalyze(clip, "clipboard", true);
        return;
      }
      const bufText = buffer.getText().trim();
      if (bufText.length >= 2) {
        dismissedKeys.clear();
        setInlineNotice("");
        scheduleGoogleDocsAnalyze(buffer.getText(), "buffer", true);
        return;
      }
      setInlineNotice(
        "Selecione um trecho no Google Docs e pressione Ctrl+C, depois clique novamente.",
        4200
      );
    }

    function statusLabelForMode() {
      if (isAnalyzing) {
        return "Analisando texto do Google Docs…";
      }
      if (sourceMode === "selection") {
        return "Analisando texto selecionado no Google Docs";
      }
      if (sourceMode === "clipboard") {
        return "Analisando texto colado / copiado";
      }
      if (sourceMode === "dom") {
        return "Analisando texto acessível do documento";
      }
      if (sourceMode === "buffer") {
        return "Analisando parágrafo digitado em tempo real";
      }
      return "Digite no documento ou selecione um trecho para revisar.";
    }

    function renderGoogleDocsPopoverContent() {
      if (!popoverEl || popoverEl.hidden) {
        return;
      }
      popoverEl.innerHTML = "";

      const header = document.createElement("div");
      header.className = "gc-popover-header";

      const brand = document.createElement("div");
      brand.className = "gc-popover-brand";
      const dot = document.createElement("span");
      dot.className = currentIssues.length > 0 ? "gc-dot gc-dot-err" : "gc-dot";
      brand.appendChild(dot);

      const titleSpan = document.createElement("span");
      if (currentIssues.length > 0) {
        titleSpan.textContent = `GrammarCraft · ${currentIssues.length} ${currentIssues.length === 1 ? "sugestão" : "sugestões"}`;
      } else if (sourceMode === "idle") {
        titleSpan.textContent = "GrammarCraft · Google Docs";
      } else {
        titleSpan.textContent = "GrammarCraft · Tudo certo";
      }
      brand.appendChild(titleSpan);
      header.appendChild(brand);

      const headerActions = document.createElement("div");
      headerActions.className = "gc-header-actions";

      const actionableCount = currentIssues.filter(
        (i) => Array.isArray(i.replacements) && i.replacements.length > 0
      ).length;
      if (actionableCount > 1) {
        const copyAllBtn = document.createElement("button");
        copyAllBtn.type = "button";
        copyAllBtn.className = "gc-btn-primary";
        copyAllBtn.textContent = "Copiar tudo";
        copyAllBtn.title = "Copia o texto com todas as correções aplicadas";
        copyAllBtn.addEventListener("click", () => {
          copyAllCorrectedText();
        });
        headerActions.appendChild(copyAllBtn);
      }

      const host = window.location.hostname || "docs.google.com";
      const pauseBtn = document.createElement("button");
      pauseBtn.type = "button";
      pauseBtn.className = "gc-icon-btn";
      pauseBtn.title = `Pausar GrammarCraft em ${host}`;
      pauseBtn.textContent = "Pausar";
      pauseBtn.addEventListener("click", async () => {
        const res = await sendMsg({ type: "toggleHostDisabled", host });
        if (res && res.ok) {
          isHostDisabled = Boolean(res.disabled);
          if (isHostDisabled) {
            currentIssues = [];
            hideAllOverlay();
          }
        }
      });
      headerActions.appendChild(pauseBtn);

      const closeBtn = document.createElement("button");
      closeBtn.type = "button";
      closeBtn.className = "gc-icon-btn";
      closeBtn.title = "Fechar";
      closeBtn.textContent = "×";
      closeBtn.addEventListener("click", () => closePopover());
      headerActions.appendChild(closeBtn);

      header.appendChild(headerActions);
      popoverEl.appendChild(header);

      const body = document.createElement("div");
      body.className = "gc-popover-body";

      if (inlineNotice) {
        const noticeEl = document.createElement("div");
        noticeEl.className = "gc-inline-toast";
        noticeEl.textContent = inlineNotice;
        body.appendChild(noticeEl);
      }

      const statusEl = document.createElement("div");
      statusEl.className = "gc-gdocs-status";
      statusEl.textContent = statusLabelForMode();
      body.appendChild(statusEl);

      const list = popoverIssues && popoverIssues.length ? popoverIssues : currentIssues;
      if (!list.length) {
        const empty = document.createElement("div");
        empty.className = "gc-empty";
        empty.textContent =
          sourceMode === "idle"
            ? "Comece a digitar no documento ou clique abaixo para revisar o texto selecionado/copiado."
            : "Nenhum erro encontrado neste trecho.";
        body.appendChild(empty);
      } else {
        for (const issue of list.slice(0, 8)) {
          const card = document.createElement("div");
          card.className = "gc-issue";

          const top = document.createElement("div");
          top.className = "gc-issue-top";

          const srcBadge = document.createElement("span");
          srcBadge.className = "gc-badge-src";
          srcBadge.textContent = sourceBadgeLabel(issue.source);
          top.appendChild(srcBadge);

          if (analyzedText && typeof issue.start === "number" && typeof issue.end === "number") {
            const cStart = utf8ByteToCharIndex(analyzedText, issue.start);
            const cEnd = utf8ByteToCharIndex(analyzedText, issue.end);
            const orig = analyzedText.slice(cStart, cEnd).trim();
            if (orig && orig.length <= 42) {
              const snippet = document.createElement("span");
              snippet.className = "gc-issue-snippet";
              snippet.textContent = orig;
              top.appendChild(snippet);
            }
          }

          const title = document.createElement("span");
          title.className = "gc-issue-title";
          title.textContent = issue.title;
          top.appendChild(title);
          card.appendChild(top);

          if (issue.explanation) {
            const desc = document.createElement("div");
            desc.className = "gc-issue-desc";
            desc.textContent = issue.explanation;
            card.appendChild(desc);
          }

          const actions = document.createElement("div");
          actions.className = "gc-issue-actions";

          if (Array.isArray(issue.replacements) && issue.replacements.length > 0) {
            for (const rep of issue.replacements.slice(0, 2)) {
              const fixBtn = document.createElement("button");
              fixBtn.type = "button";
              fixBtn.className = "gc-btn-primary";
              fixBtn.textContent = rep;
              fixBtn.title = "Aplicar ou copiar sugestão (Ctrl+V)";
              fixBtn.addEventListener("click", () => {
                applyGoogleDocsReplacement(issue, rep);
              });
              actions.appendChild(fixBtn);
            }
          }

          const snippetWord = getIssueSnippet(analyzedText, issue);
          if (isSingleWordSnippet(snippetWord)) {
            const dictBtn = document.createElement("button");
            dictBtn.type = "button";
            dictBtn.className = "gc-btn-dict";
            dictBtn.textContent = "+ Dicionário";
            dictBtn.title = `Adicionar "${snippetWord}" ao dicionário pessoal`;
            dictBtn.addEventListener("click", () => {
              addWordToPersonalDictionary(snippetWord, analyzedText);
            });
            actions.appendChild(dictBtn);
          }

          const dismissBtn = document.createElement("button");
          dismissBtn.type = "button";
          dismissBtn.className = "gc-btn-secondary";
          dismissBtn.textContent = "Ignorar";
          dismissBtn.addEventListener("click", () => {
            const key = `${issue.rule_id}:${issue.start}:${issue.end}`;
            dismissedKeys.add(key);
            currentIssues = currentIssues.filter(
              (item) => `${item.rule_id}:${item.start}:${item.end}` !== key
            );
            popoverIssues = currentIssues;
            renderGoogleDocsPopoverContent();
            renderGoogleDocsPill();
          });
          actions.appendChild(dismissBtn);

          card.appendChild(actions);
          body.appendChild(card);
        }
      }

      renderRewriteSection(body, async (proposal) => {
        if (tryDirectIframeApply(proposal.original, proposal.rewritten)) {
          const msg = "Frase melhorada aplicada no Google Docs";
          setInlineNotice(msg);
          showFloatingToast(msg);
          return;
        }
        const copied = await copyTextToClipboard(proposal.rewritten);
        const msg = copied
          ? "Frase melhorada copiada — pressione Ctrl+V"
          : `Copie manualmente: ${proposal.rewritten}`;
        setInlineNotice(msg);
        showFloatingToast(msg);
      });

      const footer = document.createElement("div");
      footer.className = "gc-gdocs-footer";

      const rewriteBtn = document.createElement("button");
      rewriteBtn.type = "button";
      rewriteBtn.className = "gc-btn-rewrite";
      rewriteBtn.disabled = rewriteState.status === "loading";
      rewriteBtn.textContent =
        rewriteState.status === "loading" ? "✨ Melhorando…" : "✨ Melhorar frase";
      rewriteBtn.addEventListener("click", () => {
        const candidateText =
          analyzedText ||
          readAnySelectionText() ||
          extractGoogleDocsText() ||
          buffer.getText();
        requestSentenceRewrite(candidateText, 0);
      });
      footer.appendChild(rewriteBtn);

      const reviewBtn = document.createElement("button");
      reviewBtn.type = "button";
      reviewBtn.className = "gc-btn-secondary";
      reviewBtn.textContent = "Revisar texto selecionado / colado";
      reviewBtn.addEventListener("click", () => {
        reviewSelectionOrClipboard();
      });
      footer.appendChild(reviewBtn);

      body.appendChild(footer);
      popoverEl.appendChild(body);
    }

    // Bind top-document listeners cleanly for Google Docs canvas mode.
    document.addEventListener(
      "keydown",
      (ev) => {
        if (!ev) {
          return;
        }
        if (ev.key === "Escape") {
          closePopover();
          return;
        }
        if (!isNonTypingKeyEvent(ev)) {
          markGdocsTypingActivity(false);
        }
      },
      true
    );

    document.addEventListener(
      "beforeinput",
      (ev) => {
        const inputType = (ev && ev.inputType) || "";
        markGdocsTypingActivity(inputType === "insertFromPaste");
      },
      true
    );

    document.addEventListener(
      "compositionupdate",
      () => {
        markGdocsTypingActivity(false);
      },
      true
    );

    document.addEventListener(
      "mouseup",
      (ev) => {
        const path = typeof ev.composedPath === "function" ? ev.composedPath() : [ev.target];
        if (path.includes(hostEl)) {
          return;
        }
        bindEventIframe();
        scheduleSelectionSync(true);
      },
      true
    );

    document.addEventListener("selectionchange", () => {
      scheduleSelectionSync(false);
    });

    document.addEventListener(
      "copy",
      (ev) => {
        const copied = cleanGoogleDocsText(
          (ev && ev.clipboardData && ev.clipboardData.getData("text/plain")) ||
            readAnySelectionText()
        ).trim();
        if (copied.length >= 2) {
          sourceMode = "selection";
          scheduleGoogleDocsAnalyze(copied, "selection", true);
        }
      },
      false
    );

    document.addEventListener(
      "paste",
      (ev) => {
        const target = ev && ev.target;
        if (
          target &&
          (target.tagName === "INPUT" || target.tagName === "TEXTAREA") &&
          (!containerEl || !containerEl.contains(target))
        ) {
          return;
        }
        const now = Date.now();
        if (lastInserted.via === "paste" && now - lastInserted.ts < 80) {
          return;
        }
        markGdocsTypingActivity(true);
        const pasted = cleanGoogleDocsText(
          ev && ev.clipboardData && ev.clipboardData.getData("text/plain")
        );
        if (pasted && buffer.insert(pasted)) {
          lastInserted = { text: pasted, ts: now, via: "paste" };
          onBufferMutated(true);
        }
      },
      true
    );

    document.addEventListener(
      "keyup",
      (ev) => {
        if (ev && ev.key === "Escape") {
          closePopover();
        }
      },
      true
    );

    document.addEventListener(
      "mousedown",
      (ev) => {
        const path = typeof ev.composedPath === "function" ? ev.composedPath() : [ev.target];
        if (path.includes(hostEl)) {
          return;
        }
        if (popoverEl && !popoverEl.hidden) {
          closePopover();
        }
      },
      true
    );

    window.addEventListener("scroll", () => scheduleReposition(false), true);
    window.addEventListener("resize", () => scheduleReposition(false));

    function checkGoogleDocsDomTextChange() {
      if (isHostDisabled) {
        return;
      }
      const domText = extractGoogleDocsText();
      if (domText === lastObservedDomText) {
        return;
      }
      lastObservedDomText = domText;
      lastGdocsTextChangeAt = Date.now();
      analysisSeq += 1;
      if (domText.length >= 2 && domText !== analyzedText) {
        scheduleGoogleDocsAnalyze(domText, "dom", false);
      }
    }

    // Watch for asynchronous mount/recreation of Google Docs editor container & event iframe.
    if (typeof MutationObserver !== "undefined" && document.body) {
      domWatchObserver = new MutationObserver(() => {
        if (domWatchDebounce) {
          return;
        }
        domWatchDebounce = setTimeout(() => {
          domWatchDebounce = null;
          if (!containerEl || !containerEl.isConnected) {
            refreshContainerBinding();
          }
          if (!boundIframe || !boundIframe.isConnected) {
            bindEventIframe();
          }
          checkGoogleDocsDomTextChange();
        }, 350);
      });
      domWatchObserver.observe(document.body, { childList: true, subtree: true });
    }

    gdocsIdlePollTimer = setInterval(() => {
      checkGoogleDocsDomTextChange();
    }, 500);

    ensureUi();
    refreshContainerBinding();
    bindEventIframe();

    // Respect persisted host-disabled state right away on Google Docs startup.
    sendMsg({ type: "getStatus" }).then((status) => {
      const disabled =
        status &&
        status.ok &&
        status.settings &&
        Array.isArray(status.settings.disabledHosts)
          ? status.settings.disabledHosts
          : [];
      if (disabled.includes(window.location.hostname || "docs.google.com")) {
        isHostDisabled = true;
        hideAllOverlay();
        return;
      }
      renderGoogleDocsPill();
      const initialDomText = extractGoogleDocsText();
      lastObservedDomText = initialDomText;
      if (initialDomText.length >= 2) {
        scheduleGoogleDocsAnalyze(initialDomText, "dom", false, FOCUS_SETTLE_MS);
      }
    });

    return {
      positionUi: positionGoogleDocsUi,
      renderPill: renderGoogleDocsPill,
      renderPopoverContent: renderGoogleDocsPopoverContent,
      buffer,
      reviewSelectionOrClipboard,
      applyGoogleDocsReplacement,
    };
  }

  if (isGoogleDocsLocation(window.location, window === window.top)) {
    isGoogleDocsMode = true;
    gdocsAdapter = initGoogleDocsAdapter();
    return;
  }

  document.addEventListener(
    "focusin",
    (event) => {
      const editable = findEditableFromEvent(event);
      if (editable) {
        activateElement(editable);
      }
    },
    true
  );

  document.addEventListener(
    "keydown",
    (event) => {
      if (!event) {
        return;
      }
      if (event.key === "Escape") {
        closePopover();
        return;
      }
      const editable = findEditableFromEvent(event);
      if (editable && !isNonTypingKeyEvent(event)) {
        markUserTyping(editable, IDLE_DEBOUNCE_MS);
      }
    },
    true
  );

  document.addEventListener(
    "paste",
    (event) => {
      const editable = findEditableFromEvent(event);
      if (editable) {
        lastPasteAt = Date.now();
        markUserTyping(editable, PASTE_SETTLE_MS);
      }
    },
    true
  );

  document.addEventListener(
    "input",
    (event) => {
      if (isApplyingProgrammaticEdit) {
        return;
      }
      const editable = findEditableFromEvent(event);
      if (editable) {
        const isPasteInput =
          (event && event.inputType === "insertFromPaste") ||
          Date.now() - lastPasteAt < 80;
        markUserTyping(editable, isPasteInput ? PASTE_SETTLE_MS : IDLE_DEBOUNCE_MS);
      }
    },
    true
  );

  document.addEventListener(
    "focusout",
    (event) => {
      if (!activeElement) {
        return;
      }
      const leaving = findEditableFromEvent(event);
      if (leaving !== activeElement) {
        return;
      }
      const nextTarget = event && event.relatedTarget;
      if (nextTarget && hostEl && (nextTarget === hostEl || hostEl.contains(nextTarget))) {
        return;
      }
      if (isTyping) {
        isTyping = false;
        clearTimeout(debounceTimer);
        debounceTimer = null;
        analysisSeq += 1;
        renderPill();
      }
    },
    true
  );

  document.addEventListener(
    "keyup",
    (event) => {
      if (event.key === "Escape") {
        closePopover();
        return;
      }
      if (!activeElement) {
        const editable = findEditableFromEvent(event);
        if (editable) {
          activateElement(editable);
        }
      }
    },
    true
  );

  document.addEventListener(
    "mousedown",
    (event) => {
      const path = typeof event.composedPath === "function" ? event.composedPath() : [event.target];
      if (path.includes(hostEl)) {
        return;
      }
      if (popoverEl && !popoverEl.hidden) {
        closePopover();
      }
      const editable = findEditableFromEvent(event);
      if (editable) {
        activateElement(editable);
      } else if (activeElement && !path.includes(activeElement)) {
        // Softly hide pill when user clicks away to a non-editable area.
        setTimeout(() => {
          const deep = resolveEditableRoot(getDeepActiveElement());
          if (!deep) {
            activeElement = null;
            detachObservers();
            hideAllOverlay();
          }
        }, 40);
      }
    },
    true
  );

  window.addEventListener("scroll", () => scheduleReposition(true), true);
  window.addEventListener("resize", () => scheduleReposition(true));

  // Detect already-focused editable element on initial page load.
  const initialEditable = resolveEditableRoot(getDeepActiveElement());
  if (initialEditable) {
    activateElement(initialEditable);
  }
})();
